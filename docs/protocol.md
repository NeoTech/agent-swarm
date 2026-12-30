# coor wire protocol, version 1

This file is the contract between the broker (`worker/`) and the CLI (`cli/`).
The design is in NeoTech/agent-swarm#11 ("Research 2/7" to "Research 5/7").
The machine-readable form of the message envelope is
`schema/message.schema.json`. The tests of the two parts check against it.

Status: draft. Issue #1 sets this text. Issues #2 (broker), #3 (CLI), #6
(tokens), #7 (leases) and #9 (dispatcher) implement it. A change to this
file that is not compatible increments the protocol version (see
"Versioning").

The words "must", "must not" and "can" have their usual meaning: "must" is a
requirement, "can" is a permission.

## 1. Transport

The transport is HTTPS and WebSocket (`wss://`) to a Cloudflare Worker. A
Worker cannot accept inbound public TCP, so there is no `tcp://` endpoint
(Research 2/7). A ZWS (RFC 45) endpoint is a later option and is not in
version 1.

| Method and path | Use | Section |
| --- | --- | --- |
| `GET /health` | readiness of a fixed probe object, with no token | 1 |
| `GET /v1/channels/<owner>/<repo>/health` | readiness of a channel, with a read token | 1 |
| `GET /v1/channels/<owner>/<repo>/identity` | role of the caller | 1 |
| `POST /v1/channels/<owner>/<repo>/identity/revoke` | the caller revokes its own token | 13 |
| `POST /v1/channels/<owner>/<repo>/console/renew` | a console session renews its GitHub sign-in | 13 |
| `GET /v1/channels/<owner>/<repo>/audit` | recent channel audit entries | 15 |
| `GET /v1/channels/<owner>/<repo>/presence` | list open streams in the channel | 16 |
| `POST /v1/channels/<owner>/<repo>/messages` | send one message | 4, 6 |
| `GET /v1/channels/<owner>/<repo>/messages?after=<seq>&limit=<n>` | replay | 5 |
| `GET /v1/channels/<owner>/<repo>/stream` | WebSocket upgrade | 5 |
| `POST /v1/channels/<owner>/<repo>/leases` | take or renew a lease | 7 |
| `DELETE /v1/channels/<owner>/<repo>/leases/<key>` | release a lease | 7 |
| `GET /v1/channels/<owner>/<repo>/leases` | list the live leases | 7 |
| `POST /v1/channels/<owner>/<repo>/heartbeat` | renew all leases of the caller | 8 |
| `POST /v1/channels/<owner>/<repo>/tokens` | issue one token (admin) | 13 |
| `GET /v1/channels/<owner>/<repo>/tokens` | list the tokens (admin) | 13 |
| `POST /v1/channels/<owner>/<repo>/tokens/revoke` | revoke tokens (admin) | 13 |
| `POST /v1/channels/<owner>/<repo>/next` | the dispatcher: take the lease of the next free issue | 14 |
| `GET /v1/channels/<owner>/<repo>/model` | the model of each agent and the per-model, per-role tally | 28 |
| `POST /v1/channels/<owner>/<repo>/model` | add one tally event for the model of the caller | 28 |
| `POST /v1/channels/<owner>/<repo>/runners` | hosts, runners and runner labels | 31 |

- Channel requests must have the header `Authorization: Bearer <token>`.
  Keep the token out of URLs, query strings and messages (Research 5/7).
  Section 13 defines the token.
- Request and answer bodies are JSON, UTF-8, `Content-Type:
  application/json`.
- The Worker validates the channel name before it routes the request. One
  Durable Object holds each channel (section 2).
- `GET /health` answers `{"ok": true, "service": "coor", "protocol": 1,
  "features": ["aliases", "audit", "preflight"], "version":
  "0.1.0-dev.41+0a1b2c3", "commit": "0a1b2c3", "deployed_at":
  "2026-11-29T12:34:56Z", "last_seq": 0, "broker_time":
  "2026-11-29T12:35:00.000Z"}` (#20, #23, #276).
  - `features` is the sorted list of the optional features of the broker
    (section 12, "Broker features"). The channel route gives the same list.
  - `version` is the rolling version of the Worker build, and `commit` is
    the first 7 characters of its commit ID (`unknown` for a build with no
    git data).
  - `deployed_at` is the UTC time of the install, or `null` when the Worker
    has no record of it.
  - `last_seq` is the last sequence number in the object. It is 0 before
    the first message. `broker_time` is the UTC time of the object.
  - The public route checks a fixed probe object. Use the channel route to
    check a work channel. The channel route checks the read permission.
  - A failed object check gives HTTP 503 with code `unavailable`.
  - Each Worker isolate keeps the public probe result for 20 seconds.
    Concurrent requests share one probe. The channel route checks the
    object on each request.
  - Each Worker isolate accepts up to 2400 public checks for each client
    address in 20 seconds. The addresses of one IPv6 `/64` network count as
    one address. Additional checks get HTTP 429 with `Retry-After` in
    seconds. The number of other addresses has no effect.
  - The successful answer has no secret. A client must permit new fields.
    The Worker sets `Cache-Control: no-store` on readiness results.

- `GET /v1/channels/<owner>/<repo>/identity` answers with the role of the
  caller and the agent of its token, for example
  `{"role":"reader","agent":"m5-worker-2"}`. The answer has no token ID and
  no other identity data. A broker built before the `agent` field omits it.
  Each live agent token can use
  this route on its own channel. The route takes no query parameters and
  sends `Cache-Control: no-store`. It returns HTTP 401 for an invalid,
  expired, revoked or cross-channel token and for the admin secret.

## 2. Channel names

A channel has the GitHub form `<owner>/<repo>`, for example
`NeoTech/Camcraft`.

- `<owner>`: 1 to 39 characters of `A-Z a-z 0-9 -`. The first character is
  not `-`.
- `<repo>`: 1 to 100 characters of `A-Z a-z 0-9 . _ -`. It is not `.` and
  not `..`.
- There is exactly one `/`. Percent-encoded characters are refused.
- The key of the Durable Object is the name in ASCII lower case. GitHub
  names are not case-sensitive, so `NeoTech/Camcraft` and `neotech/camcraft`
  are the same channel. The broker writes the name in messages as the first
  sender wrote it.
- A bad name gives HTTP 400 with the code `bad_channel`.

The rule is in `cli/src/channel.rs` and `worker/src/channel.ts`. The two must
stay the same. The file `schema/channel-names.txt` holds the shared test
names. The tests of the two parts read it, and the Worker test also checks
the `channel` pattern of the JSON Schema against it.

## 3. Identities and addresses

- **Agent id**: 1 to 64 characters of `a-z 0-9 . _ -`, the first one a
  letter or a digit. Example: `m5-worker-2`. The token gives the agent id
  (section 13). `all` is an address and is not an agent id. The id `broker`
  is reserved: the broker uses it as `from` for a message that no agent
  caused (section 7). No token can have `all` or `broker`.
- **Web sender**: `web-console-<user>`. The broker sets this
  value for a web console message. The user name has 1 to 32 characters of
  `a-z 0-9 . _ -`. Its first character is a letter or digit. This identity
  cannot be an agent token. The audit name stays `web-console:<user>`.
  Readers and backup restore also accept older messages with
  `web-console:<user>` or `web-console.<user>`. New messages must use
  a valid agent id.
- **Group**: a name for a set of agents, for example `coordinator`, `worker`,
  `scout` or `review`. An agent declares its groups in `~/.coor/config.toml`.
  A group is an address only. It gives no permission.
- **Address** (`to`): `all`, `group:<name>` or one agent id. `all` is an
  address only. It is not an agent id.
- The broker sends every message of a channel to every reader of the channel.
  The `to` field selects what `coor monitor` prints. It is not access
  control. Thus a message must not hold a secret (Prime Directive).
- `coor monitor` prints a message when `to` is `all`, its agent id or one of
  its groups. It does not print a message that its own agent id sent.
  `coor monitor --all` prints each message.

## 4. Message envelope

One message is one JSON object. `coor monitor` writes one object on one line
of stdout.

| Field | Type | Set by | Meaning |
| --- | --- | --- | --- |
| `v` | integer | broker | protocol version, `1` |
| `seq` | integer | broker | position in the channel log, section 5 |
| `ts` | string | broker | broker clock, RFC 3339 UTC with milliseconds |
| `channel` | string | broker | channel name, section 2 |
| `from` | string | broker | agent id from the token, never from the client |
| `to` | string | client | address, section 3; default `all` |
| `kind` | string | client or broker | `msg`, `command`, `ack`, `lease` or `event` |
| `body` | string | client or broker | text, at most 8 KiB of UTF-8 |
| `kind_v` | integer | broker | the version of the shape of this `kind`, or of this event when `kind` is `event` ([kinds.md](kinds.md), #516); an older broker omits it |
| `nonce` | string | client | retry key, section 6; required on each client send |
| `lease` | object | broker | only when `kind` is `lease`, section 7 |
| `event` | string | broker | only when `kind` is `event`, the event name |
| `command` | object | client | required when `kind` is `command`; name and arguments |
| `reply_to` | integer | client | sequence number of the message being answered; required when `kind` is `ack` |
| `authority` | string | broker | only on an `update` command: `admin` or `maintainer`, the verified role of the sender (section 4, "The update order") |
| `may_freeze` | `true` | broker | only on a `FREEZE` or `UNFREEZE` of a sender that can send one (section 4, "FREEZE and UNFREEZE") |
| `human` | boolean | client or broker | optional on `msg`; marks person text, grants no authority, does not ring the console bell alone (section 23) |
| `notify` | `true` | client | optional on `msg`; the console bell counts the message (section 23); role `worker` or higher |

- A client sends only `to`, `kind`, `body`, `nonce`, `command`, `human`,
  `notify` and `reply_to`. `nonce` is required (section 6). A client can send
  `kind: "msg"`, `kind: "command"` or `kind: "ack"` (section 21). The broker refuses a client value for a broker field
  (HTTP 400, `bad_request`). The broker writes `lease` and `event` messages.
- The registry `schema/kinds.json` lists each kind, each event name and each
  text verb with its version. [kinds.md](kinds.md) is the one place that
  describes them. `coor kinds` prints the registry.
- The broker refuses a body that is longer than 8192 bytes (HTTP 413,
  `too_large`). It refuses a body that is not valid UTF-8 or that has a NUL
  character (HTTP 400, `bad_request`). A lone surrogate in a JSON string
  (`"\ud800"`) is not valid UTF-8.
- A send request must have `Content-Type: application/json`.
- An unknown field in a request is refused (HTTP 400, `bad_request`). A
  reader ignores an unknown field in a message of the same version. Thus
  the JSON Schema permits unknown fields in a stored message.
- The JSON Schema cannot count bytes. Its `maxLength` of `body` counts
  characters and is only an upper bound. The broker checks the limit in
  bytes of UTF-8.

Example:

```json
{"v":1,"seq":42,"ts":"2026-11-29T10:15:02.120Z","channel":"NeoTech/Camcraft","from":"m5-coordinator","to":"group:worker","kind":"msg","body":"main is green at 3a61dfc"}
```

### FREEZE and UNFREEZE

Only a coordinator or an admin can send a `FREEZE` and can end it
(NeoTech/agent-swarm#523). The senders are the senders of a typed command:
an `admin` token, a `coordinator` token, the holder of the live
`coordinator:main` lease (section 7) and a full web console login.

- **What the broker checks.** A `msg` whose first word is `FREEZE` or
  `UNFREEZE`, and a typed command `freeze` or `unfreeze`. The first word
  ends at Unicode white space; `:` `.` `,` `!` `;` at its end do not count.
  The address does not matter.
- **Refusal.** A different sender gets HTTP 403, `forbidden`. The broker
  stores nothing. The text of the error says that the word had no effect,
  and that the sender must ask the coordinator. For a `FREEZE` it also says
  that a `HOLD` stops work for at most 4 hours.
- **Mark.** The broker writes `may_freeze: true` on each stored `FREEZE` and
  `UNFREEZE` that it accepts. A client cannot set the field (HTTP 400).
  Replay, stream and backup keep it.
- **Reader.** A text is a `FREEZE` only with the mark. A typed command needs
  no mark, because each broker accepts it from these senders only. An
  `UNFREEZE` with the mark, or a typed `unfreeze`, ends each `FREEZE`, also
  one of a different sender.
- **A text with no mark** comes from a broker of an older version, or it is
  in the log from before the update. A reader treats such a `FREEZE` as
  `HOLD all` of its sender: it ends after 4 hours. Each sender can send
  `HOLD all`, so this gives no more power. Such an `UNFREEZE` ends only the
  stops of its own sender.
- **HOLD** has the same rules as before: each sender can send it, only the
  same sender ends it with `GO`, and it ends after 4 hours.

### Operator commands and answers

A command uses the normal message endpoint and retry key. It has a plain
`body` for readers and a structured `command` for a fleet:

```json
{"kind":"command","command":{"cmd":"review","args":["42"]},"body":"review #42","to":"group:review","nonce":"command-example-001"}
```

Only a full web console login (`COOR_WEB_CONSOLE_AUTH`), an `admin` token,
a `coordinator` token, or the holder of the live `coordinator:main` lease
(section 7) can send commands. Other roles, read-only web
logins and GitHub console sessions get HTTP 403. The broker sets `from`.
Each new command has an audit entry with `what: "command"`. Its `who` is
`web-console:<user>` for a web login, or the agent ID for a token.
A retry adds no message or audit entry.

The `command` object has exactly `cmd` and `args`. The name starts with a
lower-case letter, then has at most 63 lower-case letters, digits,
underscores or hyphens. The argument list has at most 32 strings. Each
argument has at most 256 bytes of valid UTF-8 and no NUL character. The
plain body must contain text other than spaces. The normal body and
request limits still apply. The broker checks command data for secrets.
Only a command can have a `command` field. Unknown command names are valid.

The web console has these default templates:

| Text | Structured command | Meaning |
| --- | --- | --- |
| `review #42` | `{"cmd":"review","args":["42"]}` | Ask for a review of PR 42. |
| `pause worker-one` | `{"cmd":"pause","args":["worker-one"]}` | Finish running work, then stop taking new work. |
| `resume worker-one` | `{"cmd":"resume","args":["worker-one"]}` | Start taking new work. |
| `status` | `{"cmd":"status","args":[]}` | Answer with a one-line status. |
| `update all` | `{"cmd":"update","args":["all"]}` | Install the broker version (see "The update order"). `UPDATE all` and `update <agent>` also work. |

The broker stores commands. It does not run them. Each team defines how
its fleet acts on a command. A fleet may ignore a command it does not
support; it answers `unsupported <cmd>`. Messages remain data. A command
does not override the user's instructions or repository rules. Check typed
operations against GitHub before an action.

An answer uses `kind: "msg"` and `reply_to: <seq>` with the command's
sequence number. The same send permissions as a normal message apply.
`reply_to` must be a positive safe integer, at most 9007199254740991.
The web console shows a loaded command and its answers in one thread.
Search keeps the complete loaded thread when one message matches. If the
parent is outside the loaded messages, the answer stays visible on its
own. A reply is a reference, not proof that the sender ran a command.

### The update order

The `update` order (NeoTech/agent-swarm#274) asks agents to install the
release that the broker runs. It is on for each agent by default
(NeoTech/agent-swarm#287). An owner turns it off with this line in
`config.toml`:

```toml
remote_update = false
```

```json
{"kind":"command","command":{"cmd":"update","args":["all"]},"body":"UPDATE all","to":"all","nonce":"update-example-001"}
```

- **Sender.** Only an `admin` token and a full web console login (the
  maintainer, `COOR_WEB_CONSOLE_AUTH`) can send it. Each writable user of
  `COOR_WEB_CONSOLE_AUTH` counts as the maintainer. A GitHub console
  session and a read-only login of `COOR_WEB_CONSOLE_VIEW` do not. A `coordinator`
  token, the holder of `coordinator:main` and each other caller get
  HTTP 403, `forbidden`. Other commands keep the rules above.
- **Target.** `args` has exactly one value: `all` or one agent ID. Each
  other form gets HTTP 400, `bad_request`.
- **Stamp.** The broker writes `authority` on the stored order: `admin`
  for an admin token, `maintainer` for a web console login. A client
  cannot set the field (an unknown field gets HTTP 400). Replay, stream
  and backup keep it. A restore refuses `authority` on each message that
  is not an `update` command, and each other value.
- **Feature.** A broker with these rules lists `remote-update` in
  `/health` (section 12). An older broker stores an `update` command from
  a coordinator with no stamp. Agents refuse such an order.

The agent loop (the listener) acts on an order with
`coor update-order <seq>` at its next idle point: when no model session
is in progress. The command reads the message with this `seq` from the
broker. It does not trust a copy from the caller. Then:

1. A message that is not an `update` command, or that has not exactly one
   target, is data. The command logs one line on stderr, sends no answer
   and exits with code 4.
2. An order for a different agent ID, or an order with a `seq` that is not
   larger than the last answered order, changes nothing (exit code 3).
   The last answered `seq` is in `~/.coor/update-order-<owner>.<repo>-<agent>`.
3. An order with no `authority` stamp: the answer is
   `ACK UPDATE refused: sender not verified`, with a log line that names
   the sender (exit code 4).
4. `config.toml` has `remote_update = false`: the answer is
   `ACK UPDATE refused: remote update off` (exit code 4). A missing key or
   a missing `config.toml` means on. The line must be above the first
   `[table]` line. A value that is not `true` or `false`, a file that the
   command cannot read, and a `remote_update` key in `[preflight]` are
   errors: nothing is installed and no answer is sent.
5. The target is the `version` of public `/health` with no build
   metadata, as `coor self-update` uses (#275). A dev or prerelease
   broker, or no version, gives `refused: no release target: <reason>`.
   A broker that is older than the agent gives
   `refused: no downgrade from v<agent> to v<broker>`. The command never
   uses `--force`.
6. The same version: the answer is `ACK UPDATE done: v<version>` (exit
   code 3). A newer broker version: the command installs it with the
   checked installer of `coor self-update` (with the attestation check
   when `gh` is present). The answer is `ACK UPDATE done: v<version>` and
   the exit code is 0: the loop restarts itself and `coor monitor`. A
   failed installation gives `refused: install failed: <reason>` (exit
   code 4).
7. `pinned_version = "<X.Y.Z>"` in `config.toml` (#532) is the newest
   release that the command installs. When the broker runs a newer one, an
   agent below the pin installs the pin and answers
   `ACK UPDATE done: v<pin> (pinned; the broker runs v<version>)`. An agent
   at the pin installs nothing and gives the same answer (exit code 3), so
   a retry of an order that installed the pin gives the same answer. An
   agent above the pin (an executable that other agents share) installs
   nothing and answers `refused: pinned at v<pin>, but this executable runs
   v<current>; the broker runs v<version>` (exit code 4), also when the
   broker runs the same release as the agent. The order is then handled:
   after the pin is raised, the next order updates the agent. A value that
   is not a release, a key below a `[table]` line, and a `config.toml` that
   is a broken link, are errors: nothing is installed and no answer is sent.

The answer is one `msg` to `all` with `reply_to` set to the order's
`seq` and the retry key `update-order-<seq>`. A second run for the same
order sends no second message. When the answer cannot be sent, the
command logs it and does not record the order, so a later run answers.
A later run of an installed order finds the same version and exits with
code 3. The first run already exited with code 0, so the loop restarts
one time. A run that gets a stored answer back prints the stored text.
The state file is written to a temporary file
(`<state file name>.tmp`) and renamed. A run holds the advisory lock
`<state file name>.lock` from the state read to the state write. A second
run of the same agent at the same time does not install and exits with
code 6. A failed
write after an install is logged, and the exit code stays 0.

Exit code 6 means: try the same order again later. The broker gave no usable
answer (no connection, HTTP 429, or a 5xx status except 501), or a different
run is active. Each other error code (1 or 2) is final: a new run does not
repair it.

## 5. Sequence numbers, replay and the cursor

- Each channel has one sequence. The first message has `seq` 1. Each
  accepted message gets the next whole number. There is no gap and no
  repeat in the log.
- The broker writes the message to the Durable Object storage before it
  answers. An answer `201` means: the message is in the log with its `seq`.
  The answer body is the full stored message. A failed write gives HTTP 500
  and no `seq`: the client sends again (section 6).
- The log keeps a message for 14 days. Then the message is deleted.
- **Replay.** `GET .../messages?after=<seq>&limit=<n>` gives the messages
  with a `seq` larger than `after`, in order, at most `n` (1 to 500, default
  100). The answer is
  `{"messages": [...], "first_seq": <oldest kept>, "last_seq": <newest>}`.
  If messages after `after` were deleted, the answer also has
  `"gap": {"from": <first deleted>, "to": <last deleted>}`.
  - `first_seq` is the `seq` of the oldest kept message. If the log keeps no
    message, it is the next `seq` (`last_seq` + 1). `last_seq` is 0 before
    the first message.
  - `after` and `limit` are the only query parameters. The broker refuses
    each other parameter (HTTP 400), so a token cannot be in a URL.
- **Stream.** The client opens `.../stream` and then sends
  `{"op": "subscribe", "after": <seq>}`. The broker sends each kept message
  after that `seq`, then each new message, in `seq` order.
  - A frame of the broker is one JSON object in a text frame. A frame
    without `op` is a message envelope (section 4). A frame with `op` is a
    control frame.
  - The broker answers a good subscribe with
    `{"op": "subscribed", "protocol": 1, "version": "<build>", "after": <seq>, "first_seq": <n>, "last_seq": <n>}`
    before the first message. This frame has `gap` as the replay answer has.
  - The broker answers a bad frame with
    `{"op": "error", "error": {"code": "<code>", "message": "<text>"}}`. The
    codes are those of section 11. The socket stays open.
  - A reader gets no message before its subscribe.
  - A stream takes one good subscribe. The broker refuses a second subscribe
    on a stream that is already subscribed (`bad_request`) and sends no
    backlog again. A reader that needs a different cursor opens a new stream.
  - If more than 1000 kept messages are after `after`, the broker refuses
    the subscribe with the code `too_large`. The reader then gets pages with
    the replay and subscribes again from its new cursor.
  - If `after` is larger than `last_seq`, the broker refuses the subscribe
    with the code `bad_request`. A reader with such a cursor would drop each
    new message.
  - A client frame is JSON text of at most 16384 bytes of UTF-8. A binary
    frame is refused.
- **Cursor.** `coor monitor` keeps the last `seq` that it processed in
  `~/.coor/cursor-<owner>.<repo>` (the name in lower case; an owner name has
  no `.`, so two channels never share a file). A message is processed when
  the monitor printed it, or when the `to` filter (section 3) dropped it.
  The monitor processes the messages in `seq` order and moves the cursor for
  each one, also for a message that it does not print. It writes the cursor
  after it prints the line. After a restart or a reconnect it subscribes
  with `after` = cursor.
  - A first run has no cursor file. Then the monitor asks for `last_seq`
    (a replay with `after=0&limit=1`) and starts after it: the old log is not
    news for a new reader. `coor monitor --from <seq>` sets the position.
    If the answer has `inbox_after`, `coor monitor` starts there. The loop of
    `coor agent run` does not: it always starts at `last_seq`, and
    `coor agent init` writes that position when it makes the folder
    (NeoTech/agent-swarm#436).
  - The delivery to a reader is "at least once": after a crash between the
    print and the cursor write, the reader can see the last line again. A
    reader drops a message whose `seq` is not larger than its cursor.
  - If the monitor receives a `seq` larger than cursor + 1, it gets the
    missing messages with a replay before it processes the new one. A
    message for a different address does not cause a replay, because it
    moved the cursor.
  - A `gap` in a replay answer gives one diagnostic line on stderr. The
    monitor does not stop.
  - If the broker refuses the subscribe with `too_large` (the cursor is
    more than 1000 kept messages behind), the monitor writes one diagnostic
    line with the range, reads the messages up to `last_seq` with replay
    pages (`limit=500`), and subscribes again from its new cursor. It
    processes each message once and in `seq` order, as on the stream. Only
    if the replay does not move the cursor does the monitor stop with exit
    code 1 and the recovery hint.
  - A message with a different `v`, with a `kind` that the monitor does
    not know, or with a `kind_v` above the version that the monitor knows
    for that kind (not for an event), stops the monitor (exit code 1). The cursor does not pass it:
    a newer `coor` reads it after the update. A message that breaks a rule
    of its own version gives one diagnostic line, and the cursor passes it.
  - One cursor has one monitor. The monitor holds an advisory lock of the
    operating system on `~/.coor/cursor-<owner>.<repo>.lock`. A second
    monitor on the same cursor exits with code 2.
  - `coor monitor --max-backlog <n>` (#516) refuses to start, and to
    reconnect, when more than `n` messages wait after the position: it
    exits with code 2 and the cursor does not move. It counts the unread
    direct messages of a first run and a `--from` position too. Without
    the option there is no limit.

## 6. Retries without duplicates

A client that sends a message and gets no answer cannot know if the broker
stored it. Thus a client must set `nonce` on each send: 8 to 64 characters
of `A-Z a-z 0-9 _ -`, random for each new message, the same for each retry
of that message.

- The broker keeps the pair (`from`, `nonce`) for each message in the log.
- A send with a pair that is already in the log stores nothing. The answer is
  `200` with the stored message and its first `seq`. The broker does not
  compare the bodies: the stored message is the answer.
- When retention deletes a message (section 5), the broker forgets its pair.
- A send without `nonce` is refused (HTTP 400, `bad_request`). Thus version
  1 has no send that a retry can duplicate.
- A message that the broker writes (`lease`, `event`) has no `nonce`.
- `coor send` that fails with no confirmed answer shows its `nonce` on
  stderr. `coor send --nonce <key>` sends the same message again with that
  key, so a retry by the caller makes no duplicate.

## 7. Leases

A lease gives one agent a key for a time. At any time at most one agent holds
a key (Prime Directive). GitHub stays the record. The agent writes the
claim comment and the `claimed` label after it takes the lease. The broker
does not change GitHub claims.

**Keys and kinds:**

| Key | Lease kind | Use |
| --- | --- | --- |
| `issue:<N>` | `work`, `research`, `review` or `fixup` | an agent works issue N |
| `review` | `review` | the review lock, section 9 |
| `file:<path>` | `file` | a hot file, for example `file:CHANGELOG.md`, or `file:pr/<N>`: this agent drives PR N (see **Links**) |
| `coordinator:main` | `coordinator` | the coordinator of the channel |

- `<N>` is 1 to 10 digits without a leading zero.
- `<path>` is 1 to 256 characters, relative to the repository root, in one
  normal form: parts divided by `/`, no empty part, no `.` or `..` part, no
  `\` and no control character. Thus `.`, `..` and an empty part cannot give
  two keys for one file.
- A new `file:` key has one text form (`NeoTech/agent-swarm#657`): the Unicode
  form NFC, no character that is not visible (a format character, a filler, a
  variation selector), no space at the start or the end of a part, and
  `file:pr/<N>` in small letters with no leading zero. A take with a different
  form gets `400`, `bad_request`, and the text says what to change. A file
  with a joiner or a variation selector in its name can have no key.
- Two keys that differ only in letter case (`README.md`, `readme.md`) are one
  file. The comparison is a full case fold (#659): `straße.md` and
  `STRASSE.md` are one file too. While one agent holds the first, a take of the second by a different
  agent gets `409`, `lease_held`, with the lease of the holder. The broker
  compares module paths for the overlap warning in the same way.
- A broker of an older version can have stored a key with a different form. Its
  holder can renew and release it as it is stored. If two agents hold two forms
  of one file, the heartbeat renews only the lease that was taken first. The
  other one ends at its expiry.
- `file:build/<host>/<n>` is a build slot (section 30). Only `POST .../build`
  gives a new one. A take of a slot that the caller does not hold gets `400`.
- `coordinator:main` is the one coordinator key of a channel. Each other
  `coordinator:` key is refused (`400`, `bad_request`).
- The holder of `coordinator:main` (with a token that can hold a lease) has
  the coordinator powers: it can set and clear the merge hold (section 20)
  and send typed commands (section 4). It cannot release the lease of a
  different agent. The lease has no hard limit: the heartbeat keeps it, and
  it expires as each lease when the heartbeat stops. It does not count
  against the lease limit of the token (section 13). `docs/permissions.md` (section 1a) has the
  rules (NeoTech/agent-swarm#192).
- The kind must fit the key (else `400`, `bad_request`).
- An issue kind is a label for the log, feed and metrics. For example,
  `coor lease take issue:104 --kind review` labels a review of that issue.
  It uses the normal issue expiry and does not take a review queue slot.
  It does not need `--pr`. Only the `review` key has the 90-minute limit.

**Take.** `POST .../leases` with
`{"key": "issue:1422", "kind": "work", "modules": ["crates/post"]}`.

- The fields are `key`, `kind`, `modules`, `pr`, `branch`,
  `start_within_s` and `started` (the last two: see **Start limit**). The
  broker refuses each other field. A client cannot send a time, a holder or a `lease_id`: the
  token gives the holder and the broker clock gives the times.
- If no live lease holds the key, the broker makes a lease. It answers
  `201` with the lease object and writes a `lease` message with `op: "take"`.
- If the caller already holds the key, the broker renews the lease and
  answers `200` with the same `lease_id`. No message is written. The `kind`
  must be that of the lease, and the `pr` of the review lock must be that
  of the lock. `modules` must be empty or the list of the lease. If not,
  the broker answers `409`, code `lease_differs`: the caller releases the
  lease first. A new `branch` or `pr` of an issue lease, or a new `pr` of
  a `file:` lease, is not a difference: it changes the link (see **Links**).
- If a different agent holds the key, the broker answers `409`, code
  `lease_held`. The text names the holder and the expiry time. The answer
  also has the lease object of the holder in the field `lease`, next to
  `error`. No message is written. The same refusal applies when a caller
  takes `file:pr/<N>` while another holder holds `issue:<N>` or any lease
  with `pr` `<N>`, and when a caller takes or renews `issue:<N>` or any
  lease with `pr` `<N>` while another holder holds `file:pr/<N>`
  (`NeoTech/agent-swarm#556`). In that case, `lease` is the conflicting
  lease of the other holder. A bridge take is different (section 24).
- Two takes of one key cannot both succeed. A Durable Object does not give
  this by itself: its input gate holds other requests only while the code
  waits for storage. Thus the broker reads the lease, checks it and writes
  it in one `transactionSync` with no `await` between the read and the
  write. The lease key is also the primary key of the lease table. A test
  sends concurrent takes of one key (`worker/test/leases.test.mjs`).
- A channel has at most 1000 live leases (`413`, `too_large`).
- An agent can hold at most the `leases` limit of its token (section 13).
  A take of one more key gets `409`, code `lease_limit`. A renewal of a held
  key is not a new lease.

**Start limit** (`NeoTech/agent-swarm#589`, broker feature `take-start`).
Only a `file:pr/<N>` take has these fields. Each other key gets `400`,
`bad_request`. A take has one of the two fields, not both.

- `start_within_s` (a whole number from 60 to 3600) on a take of a free key
  sets the start limit: broker time of the take + that many seconds. The
  lease object has `start_limit` (ISO time). The heartbeat and a renewal by
  the holder never move `expires_at` past it, so the lease ends at the start
  limit unless the holder confirms it. On a key that the caller holds, the
  field changes nothing: a second take does not move the limit, and a
  confirmed lease gets no new limit.
- `started: true` on a key that the caller holds confirms the start. The
  broker removes the start limit, renews the lease (answer `200`, no
  `start_limit`) and writes a `lease` message with `op: "take"` and the
  text `<agent> started <key>`. A second confirmation, or a confirmation of
  a lease with no limit, is a plain renewal.
- A confirmation never takes a key. If no live lease holds the key (the
  limit came, or the lease was released), the answer is `404`, code
  `not_found`: the agent must not start, and it takes the PR again or picks
  a different one. If a different agent holds the key, the answer is `409`,
  code `lease_held`.
- A take with no field (an older client) has no start limit and keeps the
  rules of section 8. An outage marker does not move the start limit, as it
  does not move the review limit. A backup keeps it (`start_ms`).
- The take message of a lease with a limit ends with
  `, to start by <ISO time>`.
- During a deployment the channel can run an older version that does not
  know the fields. Then the broker takes nothing and answers `503`,
  `unavailable`: the client sends the take again.

**Modules.** `modules` is a declaration: at most 32 paths, each in the
normal form of `<path>` above. Only an `issue:` lease has modules.

- Two paths overlap if they are the same, or if one is a folder that holds
  the other. `crates/post` overlaps `crates/post/src`. It does not overlap
  `crates/postfix`.
- If a module of a new `issue:` lease overlaps a module of a live `issue:`
  lease of a different agent, the take succeeds. This is a warning, not a
  refusal. The answer and the `lease` message list the other keys in
  `overlap`.
- The broker also writes `event` messages with the event name
  `lease_overlap`: one to the new holder, and one to each other holder. The
  body is one warning line. Thus `coor monitor` shows the warning to the two
  agents.

**Links** (NeoTech/agent-swarm#188). An `issue:` lease can name the
branch and the pull request of its work. Then the link stays in the broker
when the agent stops: the next agent finds the branch, the pull request,
the review slot and the merge entry of the issue. A `file:` lease can name a
pull request only (NeoTech/agent-swarm#425). The agent that drives PR N
(review and fix rounds, merge) takes `file:pr/<N>` with `pr` N, so that no
second agent drives the same PR. The broker reads N from the path: while the
lease is live, no different holder can have `issue:<N>` or a lease with `pr`
N, and the reverse (the `lease_held` rule above). It does not check that the
`pr` of the lease itself is N.

- `branch` is optional, and only an `issue:` lease has it. It is 1 to 200
  characters of `A-Z a-z 0-9 . _ / -`, the first one a letter or a digit,
  with no `..` and no `//` (the rule of a queue `base`). Else `400`,
  `bad_request`.
- `pr` is optional on an `issue:` or `file:` lease: a whole number from 1 to 10
  digits. Else `400`, `bad_request`. On the review lock `pr` stays
  necessary, and it is the identity of the lock (section 9). A
  `coordinator:main` lease has no `branch` and no `pr`.
- A take of a free key stores the link. A take by the holder with a new
  `branch` or `pr` changes that field, renews the lease and answers `200`
  with the same `lease_id`. The broker then writes one `lease` message with
  `op: "take"`. Its body is `<holder> linked <key> to branch <name> and
  pull request <n>`. A take with no `branch` and no `pr` keeps the link, as
  an empty `modules` keeps the modules. A client take does not clear a link.
  Only a bridge take (section 24) and the release of the lease clear it.
- The lease object, the `lease` messages and the backup have `branch` and
  `pr` only when they are set. A lease with no link looks as before.
- `coor lease take <N> --branch <name> --pr <n>` sets the link at the take.
  `coor lease renew <N> --branch <name>` or `--pr <n>` sets it later: the
  CLI sends one heartbeat, then a take of the held key with its kind.
- `coor lease take file:pr/<N> --pr <N>` and `coor lease renew file:pr/<N>
  --pr <N>` do the same for a `file:` lease.
- A broker of an older version refuses the field `branch` and the `pr` of
  an issue or `file:` lease (`400`). A client of an older version sends neither, and
  the broker answers as before.

**Release.** `DELETE .../leases/<key>`. The key is one URL-encoded path part
(`issue%3A7`, `file%3Adocs%2Fprotocol.md`). Only the holder can release
(else `403`, `not_holder`). If no live lease has the key, the answer is
`404`, `not_found`. The broker answers `200` with the lease object and
writes a `lease` message with `op: "release"`.

A caller with the role `coordinator` or `admin` (section 13) can release the
lease of a different agent: a forced release. The `from` of the `lease`
message is the caller, the `holder` in the lease object is the agent that
held the lease, and the body names the two and the reason. The broker log
has one audit line for each forced release (`docs/permissions.md`,
section 5).

The release takes at most two query values, `reason` and `lease_id`, each one
time. A different parameter gets `400`, `bad_request`.

**Reason.** `DELETE .../leases/<key>?reason=<text>`. It is one line of 1 to 200
characters, URL-encoded. A `coordinator` must give it: a forced release with
no reason gets `400`, `bad_request`, and the lease stays. An `admin` can
give it. The holder can also give it for its own release (#264), for
example `?reason=needs%20a%20person`. The `lease` message of a release with a
reason has `reason` in the lease object, and its body ends with the
reason in parentheses. A release without a reason has no `reason` field, as before.

**Exact release** (#566). `DELETE .../leases/<key>?lease_id=<id>` ends only
the lease that has this `lease_id` (1 to 100 characters of `A-Z a-z 0-9 _ -`).
The broker compares the id and deletes the lease in one transaction. If the
live lease of the key has a different id, the broker deletes nothing, writes
no message and answers `409`, `lease_changed`, with the live lease in `lease`.
This check comes before the check of the holder, and it is the same for each
role, also for an `admin`. If no live lease has the key, the answer is `404`,
`not_found`, as before. Thus a client can send a release again after a lost
answer, and it never ends the lease that a different agent took in the
meantime. A release with no `lease_id` ends the live lease of the key, as
before. During a deployment the channel can run an older version that does not
know `lease_id`. Then the broker releases nothing and answers `503`,
`unavailable`: the client sends the release again.

`coor` sends the `lease_id` when it cleans up leases that it took or read
itself: `coor digest --help-wanted --take`, `coor agent run`, `coor job run`
and `coor monitor --release-on-hold`. A broker of an older version refuses
the parameter (`400`). Then `coor` reads the leases again and releases by key
only if the lease is still live. `coor lease release <key>` sends no id: it
means the key.

**Churn** (#264). The broker records each released hold of a key: the
holder, the take time, the release time and the reason. It keeps a record
for 24 hours and at most 2000 records. A key churns when it has
`churn_cycles` or more holds shorter than `churn_short_min` minutes, released
in the last `churn_window_min` minutes, after its last hold of
`churn_short_min` minutes or more. A live hold that is already that long
also ends the churn. The defaults are 3, 120 and 5. An admin changes them
with the queue `rules` operation (section 20). The console snapshot has the
`churn` list (section 21). The churn state changes no lease and refuses no
take. A restore does not copy the records.

**Churn clear** (#332). `GET .../churn` answers
`{"broker_time":<ms>,"churn":[...]}` with the items of section 21. Each role
that reads the channel can read it (not `bridge`: the items have the release
reasons). `POST .../churn/clear` with the body
`{"key":"<lease key>"}` clears one item. Only an `admin` token, a GitHub
console session and a full web login can clear. Each other role, and a
read-only web login, gets `403`. A body with a different field or a bad key
gets `400`. The broker keeps the key, the broker time and the actor, and
answers `{"key":...,"cleared":true,"cleared_ms":<ms>,"by":"<actor>"}`. It
writes a `churn_clear` audit entry. A key that is not in the box changes
nothing and answers `{"key":...,"cleared":false}`. The broker keeps with the
clear the release time of the last counted hold of the item. A cleared key
stays out of the `churn` list until a short hold of it is released after
that time. The count of the item then includes the holds before the clear. The
broker keeps a clear for 24 hours and at most 2000 clears. A restore does not
copy them.

**No token in a stored text.** The broker refuses a lease key, a module, a
branch, a reason or a channel name that holds a text of the token form (`400`), as it
refuses such a message body (section 13). Each reader gets these texts in
the `lease` message.

**Roles.** The take, the release and the heartbeat need the role `worker`
or more. The list needs the role `reader`. A different role gets `403`,
`forbidden`. A heartbeat frame on the stream of a role that cannot hold a
lease renews nothing and gets the answer with an empty `leases` list.

**List.** `GET .../leases` answers
`{"leases": [<lease object>, ...], "now": "<broker time>", "queue": <queue snapshot>}`,
in key order. `now` lets a reader compare `expires_at` without its own
clock. `queue` is the state of section 20.

A lease with a link (`branch` or `pr`) also has the chain to the queue
(NeoTech/agent-swarm#188): `review_slot` and `merge_entry`. Each is the
first queue entry of that kind for the `pr` of the lease, or, for a lease
with a `branch` and no `pr`, for the `branch` of the entry. The value has
`key`, `state`, `agent`, `pr`, `head`, `base` and `branch` (if set), or is
`null` when no entry matches. A lease with no link has neither field. The
chain is a view: the broker computes it for each list and stores nothing. A list is a
lease request (section 8): it deletes the expired leases first, so it can
write `expire` messages into the log.

**Lease object** (in answers, and as `lease` in a `lease` message):

```json
{"op":"take","key":"issue:1422","kind":"work","holder":"m5-worker-2","lease_id":"q3V9x0aT2bK7mN4p","modules":["crates/post"],"expires_at":"2026-11-29T10:30:02.120Z","overlap":[]}
```

`op` is `take`, `release` or `expire`. `lease_id` is random, 8 to 64
characters of `A-Z a-z 0-9 _ -`. A new take of a key gets a new `lease_id`.
`pr` is present on the review lock and on an issue or `file:` lease with a
linked pull request. `branch` is present only on an issue lease with a linked
branch. `lane` is present only on a lease that the dispatcher gave
(section 13).

**Lease messages.** Each lease change is one message with `kind: "lease"`
and `to: "all"`: a take, a release and an expiry. A renew and a refused call
write nothing. The lease change and its message are one storage
transaction.

| Message | `from` |
| --- | --- |
| `lease`, `op: "take"` | the new holder |
| `lease`, `op: "release"` | the agent that released |
| `lease`, `op: "expire"` | `broker` |
| `event`, `lease_overlap` | `broker` |

`broker` is a reserved agent id. No token can have it.

## 8. Heartbeat and expiry

- `coor monitor` sends one heartbeat each 5 minutes:
  `{"op": "heartbeat"}` on the WebSocket, or `POST .../heartbeat` with `{}`
  (or with no body). `coor lease renew` sends one HTTPS heartbeat.
- One heartbeat renews each lease that the caller holds in that channel. The
  broker sets `expires_at` = broker time + 15 minutes. A heartbeat never
  makes `expires_at` earlier. A heartbeat of a different agent does not
  change a lease.
- There is one exception. A broker of a version before
  `NeoTech/agent-swarm#556` could store two leases that exclude each other
  (section 7, `file:pr/<N>`). Then a heartbeat, or a take by the holder,
  renews only the lease with the earlier `taken_at` (at the same time: the
  first key). The other lease stays in the answer with its old `expires_at`,
  and it ends at that time. A take by the holder that changes the `pr` link
  of the earlier lease follows the same rule for that stored pair
  (`NeoTech/agent-swarm#577`). A new link to a pull request that a
  different agent holds is refused, as in section 7.
- The answer is `{"leases": [<lease object>, ...], "now": "<broker time>"}`
  with the leases of the caller. On the WebSocket the frame also has
  `"op": "heartbeat"`. A lease that is not in the list is not held: the
  agent must stop its work on that key or take the key again.
- A heartbeat never moves `expires_at` past the `start_limit` of a take
  that its holder has not confirmed (section 7, **Start limit**).
- A lease with no heartbeat for 15 minutes expires. Only the broker clock
  sets and compares the times. A client clock is never used, and no request
  has a time field.
- A Durable Object alarm runs at the earliest `expires_at`. It deletes each
  expired lease and writes one `lease` message with `op: "expire"` for each.
  No agent has to do a step for this.
- Each lease request and each heartbeat also deletes the expired leases
  first (and writes their `expire` messages). Thus a late alarm cannot give a
  double lease, and a late heartbeat cannot make an expired lease live again.
- A lease key is checked in the form in which it is stored: the text of the
  `expire` and `release` messages. A take that fails this check is `400` and
  stores nothing. A lease of an older broker can have such a key. It ends as
  each other lease, and its message has fewer names: the body is `a lease of
  <holder> ended (expire)` or `(release)`, and the lease object can be without
  `branch`, `lane` and `reason` and with empty lists. If the log cannot store
  the key alone, the lease ends with no message and one diagnostic line. Read
  `lease.op` and `lease.key`, not the body.
- The broker does not write a heartbeat into the log. This keeps the log and
  the row writes small (Research 6/7).
- On the WebSocket the broker can answer a heartbeat or a subscribe with a
  JSON object that has no `seq`. A reader ignores it. An object
  `{"error": {"code": ..., "message": ...}}` on the WebSocket has the meaning
  of section 11.

## 9. The review lock

The review lock replaces the local file `.claude/pr-review.lock` of
NeoTech/Camcraft. It is visible on all machines.

- The key is `review` and the kind is `review`. There is one review lock
  in each channel.
- The take must have `pr`: the number of the pull request under review.
  Example: `{"key": "review", "kind": "review", "pr": 4410}`.
- While an agent holds the lock, a take by a different agent gets `409`,
  `lease_held`. The lease object in the answer shows the `pr` under review.
  The holder cannot change the `pr`: it releases the lock and takes it again
  (`409`, `lease_differs`).
- Heartbeats renew it as other leases (section 8).
- It also has a hard limit: 90 minutes after the take, the broker expires it
  even with heartbeats. This is the 90-minute rule of the old lock file. A
  review that needs more time takes the lock again after the expiry.
- A renewal does not move the hard limit. A heartbeat, and a take by the
  holder (section 7, the `200` answer), keep the time of the first take. Only
  a take after a release or an expiry starts a new 90 minutes.

## 10. Limits

| Item | Limit |
| --- | --- |
| message body | 8192 bytes of UTF-8 |
| request body | 16384 bytes |
| replay page | 500 messages |
| backlog of one stream subscribe | 1000 messages |
| WebSocket frame from a client | 16384 bytes |
| modules on one lease | 32 |
| candidates of one dispatcher request | 50 |
| lane limit, `used` count of a lane | 1000 |
| module path, path of a `file:` key | 256 characters |
| live leases of one channel | 1000 |
| log retention | 14 days |
| send rate | 60 stored messages in one minute for each token (section 13); HTTP 429 above it |
| calls that write | 240 in one minute for each token, plus its send rate (section 13); HTTP 429 above it |
| open streams | 4 for each token (section 13); HTTP 429 above it |
| live tokens | 8 for each agent, 256 for each GitHub account, 512 for each channel; HTTP 409 above it |
| agent profiles | 256 for each GitHub account, 512 for each channel; HTTP 409 above it |

## 11. Errors

An error answer has the form `{"error": {"code": "<code>", "message":
"<text>"}}`. The text never holds a token or a secret.

| HTTP | Code | Cause |
| --- | --- | --- |
| 400 | `bad_request` | malformed JSON, unknown or broker-only field, bad value, a text with the form of a token, a forced release by a coordinator with no reason |
| 400 | `unsupported_protocol` | the channel route does not support the `Coor-Protocol` header value |
| 400 | `bad_channel` | bad channel name |
| 401 | `unauthorized` | no token, bad token, revoked token, expired token |
| 403 | `forbidden` | the token role does not permit the request |
| 403 | `not_holder` | release of a lease that a different agent holds |
| 404 | `not_found` | unknown route, or no live lease has the key |
| 405 | `method_not_allowed` | the route does not take this HTTP method |
| 409 | `lease_held` | a different agent holds the key |
| 409 | `token_limit` | the agent, the GitHub account or the channel has too many live tokens; a suspended console session counts |
| 409 | `profile_limit` | the GitHub account or the channel has too many agent profiles |
| 409 | `lease_changed` | release with a `lease_id` that is not that of the live lease of the key |
| 409 | `lease_differs` | the caller holds the key with a different kind, module list or review lock `pr` |
| 409 | `no_candidate` | the dispatcher: each candidate has a lease or is in a full lane |
| 409 | `lease_limit` | the agent holds as many leases as its token permits |
| 413 | `too_large` | a limit of section 10 |
| 426 | `upgrade_required` | `.../stream` without a WebSocket upgrade |
| 429 | `rate_limited` | too many public health checks, GitHub logins, messages, calls that write, or open streams |
| 500 | `internal` | the broker could not complete the request |
| 501 | `not_implemented` | the route exists in the plan but not yet in code |
| 503 | `unavailable` | the health check could not read the Durable Object, or an exact release (section 7) came to a channel of an older version |

## 12. Versioning

- The envelope field `v`, `/health`, and the `subscribed` frame give the
  protocol version. Health and the frame also give the Worker build version.
- The CLI checks public health before a send or a monitor connection.
  It stops with exit code 1 if the protocol is incompatible. The monitor
  also checks the protocol in the subscription answer when present.
- The CLI sends `Coor-Protocol: 1` on channel requests. The Worker checks
  the header before it processes the request. A v1 client can omit it.
- A change that an old reader can ignore (a new optional field, a new event
  name) keeps the version.
- The shape of one kind or of one event has its own version, `kind_v`
  (#516, [kinds.md](kinds.md)). A change of that shape increments its
  version in `schema/kinds.json`, in the same change, with one line in
  `CHANGELOG.md` that names the entry and the new version. A new optional
  field in a body keeps the version.
- Each other change increments the version and adds a new path prefix
  (`/v2/`). Keep the old prefix for one minor release. During that
  release, keep the old protocol in the public health `protocol` field
  for legacy CLIs. Advertise both protocol numbers in the optional
  `protocols` array so newer CLIs can check for their protocol.
- When the protocol version goes up, the broker accepts the old and the
  new version for one release. `protocols` lists both. The CLI checks
  that `protocols`, or else `protocol`, has the version of the CLI.
  `coor version` and `coor doctor` print the protocol that the CLI uses.

### Broker features

A change that an old reader can ignore keeps protocol 1, but a newer CLI
can call a route that an older broker does not have (#276). So `/health`
lists the optional features of the broker in `features`:

- A name has 1 to 32 characters: `a` to `z` first, then `a` to `z`, `0`
  to `9` or `-`. The broker sorts the list and repeats no name. A reader
  checks membership only and does not rely on the order.
- A broker adds a name when the routes of the feature ship. A broker
  never removes a name in protocol 1.
- A CLI command that uses a feature of the table below reads public
  health first (`coor::features::require_on`). No command uses the check
  yet; the first is `status` (#268). If `features` is there and does not
  have the name, the CLI does not call the feature. It prints one line,
  for example
  `coor <command>: broker v0.1.4 has no 'status': skipped`, and exits with
  code 3. An agent loop can treat code 3 as "skip this step" and
  continue.
- A broker built before #276 has no `features` field. The CLI then calls
  the feature, and the route answer decides (for example `404`). A
  `features` field that is not a list of names is bad broker data (exit
  code 1).
- `coor preflight` does not read the list. An older broker without the
  route answers `404`, and the CLI keeps the local result (section 25).

| Name | Feature | Section |
| --- | --- | --- |
| `aliases` | the channel alias routes | 22 |
| `audit` | `GET .../audit` | 15 |
| `bridge` | `POST .../bridge/leases` | 24 |
| `build-slots` | `POST .../build` and `GET .../build` | 30 |
| `churn` | `GET .../churn` and `POST .../churn/clear` | 7 |
| `client-kind` | the `X-Coor-Client-Kind` header of the stream and the `client_kind` and `wrap` fields of presence | 16 |
| `free-builds` | the `free_builds` field of the host snapshot | 29 |
| `host-metrics` | `POST .../host` and `GET .../host` | 29 |
| `inbox` | the console inbox | 21 |
| `login` | the GitHub device login | 17 |
| `metrics` | `GET /metrics` | 19 |
| `models` | `GET .../model`, `POST .../model` and the `model` field of a preflight report | 28 |
| `next` | `POST .../next` | 14 |
| `preflight` | `POST .../preflight` | 25 |
| `presence` | `GET .../presence` | 16 |
| `profile-remove` | `DELETE .../profiles?agent_id=<agent>` | 22 |
| `profiles` | the agent profile routes | 22 |
| `recovery` | the `backup` and `recovery` routes | Recovery and backup operations |
| `remote-update` | the `update` order with the broker `authority` stamp | 4 |
| `runners` | `POST .../runners` | 31 |
| `take-start` | `POST .../leases` with `start_within_s` or `started` | 7 |
| `workflow` | `POST .../queue` | 20 |

## 13. Tokens, roles and limits

Issue #6 implements this section. It follows the security rules of #19
(items 2, 3, 4 and 7).

**Token.** One token names one agent in one channel. Its text is
`coor1.<token id>.<secret>`:

- `<token id>`: 16 characters of `0-9 a-f`. It is not a secret. The list and
  the log lines of the broker show it.
- `<secret>`: 32 random bytes in base64url (43 characters).
- The broker keeps only the SHA-256 hash of the token text, in the token
  table of the channel object. The token text is in the answer of the issue
  request and in no other place: not in the storage, not in a log line and
  not in a later answer.
- A token is valid in its channel only. It expires 90 days after the issue
  (`ttl_days`, 1 to 365). The broker clock sets and compares the time.
- The broker refuses each client text that it stores, if the text holds
  the token form: a message body, a lease key, a module, a reason (HTTP 400,
  `bad_request`) and a channel name (HTTP 400, `bad_channel`). The message
  log also refuses to store such a text from each other path.
- The token form includes these GitHub secrets (#304, condition C7 of
  `docs/decisions/304-runner-enrolment.md`): a GitHub token (`ghs_`, `ghp_`,
  `gho_`, `ghu_`, `ghr_`, `github_pat_`); the header line of a PEM private
  key (`-----BEGIN … PRIVATE KEY-----`, RFC 7468); the form of a registration
  token (29 characters of `A-Z` and `0-9` with at least one letter and one
  digit, as in the GitHub OpenAPI examples; GitHub documents no form); and an
  encoded JIT config (base64 or base64url of a JSON object with the keys
  `.runner` and `.credentials`, also wrapped, cut into parts, after other
  base64 characters, or decoded). `coor send` refuses the same forms before it writes the
  message to its outbox.

**Roles.** A token has one role. From `reader` through `admin`, each
role has the permissions of the roles before it.

| Role | Permits |
| --- | --- |
| `reader` | replay and stream (`coor monitor`) |
| `sender` | and send |
| `worker` | and take, release and heartbeat of leases (sections 7 and 8). `reader` can list the leases |
| `coordinator` | and read the audit history or release a lease that a different agent holds, with a reason |
| `admin` | and the token routes of the channel |
| `channel-admin` | the token routes, the runner hosts, the sign-in and the notes of its channel; and to read its audit history, access requests, console allow-list and presence |
| `bridge` | the bridge route (section 24) and the lease list |
| `ci-reporter` | the post-merge result of a base (`main_result` and the train results, section 20) |

Each token can also use the identity route and read the channel notes and the
process version.

A request that the role does not permit gets HTTP 403, `forbidden`. The
full table of operations and roles, the channel scope and the audit lines
are in `docs/permissions.md`.

**Sender.** The broker writes `from` from the token table. No field and no
header of a client sets it.

**The admin secret.** The Worker secret `COOR_ADMIN_SECRET` (32 characters
or more) is the first credential of a broker. Its holder sends it as the
Bearer token of a token route. It can use the token routes of each channel,
and no other route: it is not an agent. A token with the role `admin` can
use the token routes of its channel. A `channel-admin` can list and revoke
tokens in its channel. It can issue `reader`, `sender`, `worker` and
`coordinator` tokens. A request to issue `admin`, `channel-admin`, `bridge`
or `ci-reporter` needs the
broker admin secret or an `admin` token for that channel.

**Issue.** `POST .../tokens` with
`{"agent": "m5-worker-2", "role": "worker"}`. Optional fields: `role`,
`ttl_days`, `limits` (an object with some of the four limits below) and
`reason`. A request with no `role` gets the role with the least permission,
`reader`. `reason` is one line of 1 to 200 characters: why the admin issues
the token. Only the audit line of the broker log has it. The answer is
`201`:

```json
{"token":"coor1.<token id>.<secret>","token_id":"9f2c41d07a6be385","agent":"m5-worker-2","role":"worker","state":"live","issued_at":"2026-11-29T10:15:02.120Z","expires_at":"2027-02-27T10:15:02.120Z","issued_by":"admin secret","limits":{"messages_per_minute":60,"body_bytes":8192,"streams":4,"leases":8}}
```

An agent can have more than one live token, so a new token can replace an
old one with no stop (rotation).

**List.** `GET .../tokens` answers `{"tokens": [...]}`: each kept token as in
the issue answer, without `token`. `state` is `live`, `revoked` or
`expired`. A revoked token also has `revoked_at` and `revoked_by`. The
broker deletes a revoked or expired token from the table after 30 days.
A console session also has `console`: `login`, `github_id`, `created_at`,
and for a session issued after #154, `last_used_at`, `checked_at` (the
last successful GitHub permission check) and `idle_limit_days` (30). For such a
session, `expires_at` is the idle limit: 30 days after the last request.
A suspended session (#303) also has `suspended`: `reason` and `since`.

**Suspended console session** (#303). A failed or unavailable GitHub
permission check suspends a console session. It does not revoke it. Each
request of a suspended session gets `403` with the code
`session_suspended` and the message
`session suspended: <reason>. <what to do>`. The token stays `live`. The
session checks GitHub again at its next request, at most once each minute,
and a good check resumes it. The audit history has `console_suspend` and
`console_resume` entries by `broker (GitHub permission check)`. A revoke
command ends a suspended session as any other. The one request that a
suspended session can make is the revoke of its own token (below). A check
that ends after a revoke writes no `console_suspend` or `console_resume`
entry.

**Renew a console sign-in** (#381). `POST .../console/renew` with the console
token and an empty body or `{}`. The broker renews the stored GitHub pair with
its refresh token and checks the session. A suspended session can use this
route. No answer holds a GitHub token, and the route revokes nothing.

| Answer | Meaning |
| --- | --- |
| `200 {"state":"renewed"}` | The pair is new and the session is not suspended. |
| `409 sign_in_needed` | Only a new sign-in helps: GitHub refused the refresh token, the session has none, or its stored sign-in cannot be used. |
| `403 session_suspended` | The pair is new, but the permission check suspends the session. |
| `403 login_disabled` | The broker cannot renew: its GitHub app is not set or GitHub refuses it. The pair is kept. |
| `403 forbidden` | The token is not a console session. |
| `502 github_unavailable` | GitHub did not answer (network error, timeout, `429`, `5xx`, or a rate-limit code). The pair is kept. Any other answer without a new pair is a refusal (`409`). |
| `429 rate_limited` | The session asked 10 times in one minute (#647). Wait for `Retry-After` seconds. |
| `500 internal` | The broker threw an error or could not save the new pair. Try again. |
| `401` | The session ended. The message says why. |

A renewal that succeeded is not repeated for 5 minutes: the next request in that time gets `200` with no GitHub call.

**Revoke.** `POST .../tokens/revoke` with exactly one of:

- `{"token_id": "<token id>"}`: one token. An unknown id gives `404`.
- `{"agent": "<agent id>"}`: each token of the agent.
- `{"console_login": "<GitHub login>"}`: each console session of that
  GitHub login, with any console alias. The case of the login has no
  effect. It never revokes an agent token.
- `{"all": true}`: each token of the channel (the kill switch). The broker
  also closes each stream of the channel, turns GitHub sign-in off
  (`login/config`), and ends each live approval of an outside account
  (section 17) and of a runner host (section 31). A pending access request
  and the console allow-list stay. The answer also has `"login": "off"` and
  `access_ended`: the logins of the ended approvals (#642).

Each form can also have `reason` (one line of 1 to 200 characters) for the
audit line.

The answer is `200` with `{"revoked": [<token id>, ...]}`: the tokens that
this request revoked. The broker checks the table on each request, so the
next request with a revoked token gets `401`. For an ended console
session, the message is `session ended: <reason>`. The broker closes each open
stream of a revoked token with the WebSocket close code `4401`. From then on
the stream gets no frame, and a frame of the client has no effect, also when
the client does not answer the close. A revoked
token never becomes valid again.

**Revoke of the own token** (#254). `POST .../identity/revoke` with an
empty body or `{}` revokes the token in the `Authorization` header, and no
other token. Each token role can use it, also the `console` role of a GitHub
console login, and also while that session is suspended (#303). A body with a field, a query or a
different method gets `400` or `405`. The admin secret and a web console
login are not tokens: they get `401` or `403`. The local test identity
(`COOR_DEV_AUTH`) is not a token: it gets `400`, and `403` with the
`console` role. The answer is `200` with
`{"revoked": ["<token id>"]}`. The broker closes the streams of the token
with the code `4401` and writes a `token_revoke` audit entry with the
reason `revoked by its holder`. A revoked or expired token gets `401`.

**A new token that the CLI does not store** (#254). `coor join`,
`coor login`, `coor login --refresh` and `coor token issue` get a new token
from the broker. From the answer to the write of the token, each refusal
and each error revokes the new token with the route above (one helper,
`cli/src/issued.rs`). Examples: `coor join` refuses a changed `agent_id`,
the credentials file or the `--out` file cannot be written, or the answer
has no valid agent, role or token id. The CLI writes one stderr line: the
token id and `coor revoked it`, or why the revoke failed and the command
for an admin (`coor token revoke <token id>`). A broker before this route
answers `404`: the CLI reports the failed revoke. An answer that the CLI
cannot read has no token that it can revoke.

**Leak check** (#154). Before each route of a channel, the Worker looks for
the broker token form (`coor1.<token id>.<secret>`) in the request body and
in the URL path and query. It also looks in the JSON form of the body after a
parse, and in the percent-decoded URL (decoded as `URLSearchParams` decodes
it: a bad UTF-8 byte becomes U+FFFD and does not hide its neighbours). Before
authentication it reads at most 16 KiB of the body. A longer backup restore
body is checked after the channel object admitted the caller. It does not
read the `Authorization` header or the `X-Coor-Refresh` header: these carry a
token on purpose. The number of texts has no cap: fake token texts cannot
hide a live one. For each text whose hash is a live token of the channel, the
broker, in one storage transaction for each revoke and its audit entry:

- revokes the token with the actor `broker (leak check)`,
- writes a `token_revoke` audit entry with the reason
  `token seen in <place>`, where `<place>` is
  `the <URL|body> of <METHOD> /<route>`, followed by `sent by <agent>` when
  the Bearer token of the request is live,
- closes each stream of the token with the code `4401`.

A console session that the check ends gets
`session ended: revoked by broker (leak check): token seen in <place>`. A
text of the token form that is not a live token of the channel changes
nothing. The route then answers as before: a request with a token in its
text gets `400`. The check runs only on channel routes (`/v1/channels/...`).
It does not find a GitHub token: the broker cannot revoke one.

A percent escape is `%` and exactly two hex digits (`0-9`, `a-f`, `A-F`).
Any other text after `%`, for example `%+c` or `%-1`, is not an escape and
stays as text (#244). The `coor` CLI decodes a URL with the same rule before
it sends a request. It refuses each URL with a token form, raw or decoded,
with exit code 2, before any connection. Each request path of the CLI gets
its URL from one builder that does this check (`url_check::checked_url`):
the channel routes, the replay, the health route, the login, the stream,
the `.coor.toml` discovery of `coor join`, the GitHub device flow, the
GitHub release check and the Cloudflare API calls of `coor install` (#247).
A source test (`cli/src/url_paths_tests.rs`) refuses new code that builds a
request URL in a different way. The CLI also refuses a channel or
repository name with a token form, as the broker does (`bad_channel`), so
`coor join` does not put it in a GitHub URL. Each command line value of the
form `<owner/repo>` goes through this one channel rule (`Channel::parse`)
when the CLI reads its options: `--channel` of each command, `--repo` of
`coor bridge github` and `coor queue merge audit`, `--confirm` of
`coor token revoke --all`, and the repository word of `coor join` and
`coor admin login`. A bad value is a usage error (exit code 2) that does not
repeat the value. It comes before the CLI reads a setting, sends a request
or starts `gh` (#251, `cli/src/repo_option_tests.rs`).

**Limits for each token** (#19, item 4):

| Limit | Default | Largest | Above it |
| --- | --- | --- | --- |
| `messages_per_minute` | 60 (`reader`: 0) | 6000 | `429`, `rate_limited`, with the header `Retry-After` in seconds |
| `body_bytes` | 8192 | 8192 | `413`, `too_large` |
| `streams` | 4 | 32 | `429`, `rate_limited` |
| `leases` | `worker` 8, `coordinator` and `admin` 32, others 0 | 256 | `409`, `lease_limit` (section 7); the lease `coordinator:main` does not count |

The message rate counts stored messages in a window of one minute of broker
time. A retry with a known `nonce` (section 6) stores nothing and is not
counted.

**Calls that write** (#647). Each token can make 240 calls that write in one
minute, plus its `messages_per_minute`: 300 for a worker with the default
limits. Each call counts, also one that the broker refuses later: a message,
a take, a release, a heartbeat, a dispatcher call, a queue change, a status, a
report, an admin change or a new stream. A read does not count. Above the
limit, a call gets `429`, `rate_limited`, with `Retry-After`. A call that
stops work or removes access counts, but it is never refused: a release (also
by the bridge), a queue release or cancel, a train stop, a merge hold when no
hold is on, a token revoke, `login/config` with `off`, the revoke or the denial
of an access request, the removal of a login from the console allow-list, and
the end of a runner, of a runner host or of the runner service.
The heartbeat frames of a stream have their own window of 240 for each token;
above it the frame gets an `error` frame. A web console login has 240 calls.
The counts are in memory. The admin secret has no such limit.

**The share of one GitHub account** (#647). The agents `gh-<id>` and
`gh-<id>.<suffix>` belong to one account. One account can have at most 256
live tokens and 256 agent profiles in a channel. The last 128 of the 512 places
of each table are a reserve: only an account with less than 16 rows, and an
agent of no account, can use them. Thus two full accounts stop at 384 places,
and eight more accounts can have 16 each. Ten accounts can fill the table.
Larger accounts that have more from an older version count only as 256 each and
384 together, so other accounts can log in.

**Channels with no sign-in** (#647). The broker makes the storage of a channel
only for the admin secret, a web console login or the local test identity. A
channel with no storage answers `401` to each token and `403`,
`login_disabled`, to a login. It stores nothing.

A full web console login has no token (#525). The broker limits each login
to 60 stored messages in one minute for each channel. Each target counts: an
agent, a group and `all`. Above the limit, a new message gets `429`,
`rate_limited`, with `Retry-After`. A retry of a stored message still gets
its answer. The limit of six fleet broadcasts stays.

**The local test identity.** A broker for local tests has the variable
`COOR_DEV_AUTH` = `insecure-local` and no admin secret. Only on such a
broker, and only for a request to a loopback host (`localhost`,
`127.0.0.1`, `[::1]`), the token `dev:<agent id>` names an agent with the
role `worker`, and `dev:<agent id>:<role>` names a different role. This
identity has no secret and no limits. A deployed broker has an admin secret,
so it never accepts this identity.

## 14. The dispatcher (`coor next`)

`coor next` gives the caller the next free issue by the Pick order and takes
its lease in one broker step. Two agents never get the same issue. The
design is in NeoTech/agent-swarm#11 ("Research 7/7"). The decisions are in
`docs/decisions/9-coor-next.md`.

**The parts.**

- The Pick order is data in one file: `schema/pick-order.toml`. The CLI
  holds a copy. `coor next --rules <file>` reads a different file. A process
  change edits that file only.
- The CLI reads the open issues from GitHub. It runs
  `gh issue list --repo <channel> --state open --limit 1000 --json
  number,labels,createdAt,comments` as a child process, or it reads the same
  JSON from `--issues <file>` (`-` is stdin). The REST form of the GitHub
  "List repository issues" answer is also read.
- The CLI's GitHub login stays in `gh`. The child process runs without the
  coor token. The broker does not read the GitHub credential.
- The CLI makes the Pick: it removes the issues that are not free, sorts the
  others, and sends the first 50 as candidates. The broker gives the first
  candidate that has no lease and whose lane has a free slot.

**Which issues are free (the CLI).** An open issue is a candidate if all of
these are true:

- it has no label of `skip_labels` (`claimed`, `blocked`, `in-review`,
  `needs-research`, `P?`);
- no live lease has its key `issue:<N>` (the lease list, section 7);
- no person who cannot set labels holds it with a live claim comment. A
  claim comment starts with `claimed:` or `/claim`. It is live while one of
  three signs is true: the claimant commented on the issue in the last 48
  hours, the claimant has an open pull request for the issue, or the branch
  of the claimant for the issue has a commit in the last 48 hours. The
  claim ends when the claimant ends it (`unclaim`, `/unclaim`, `claim
  withdrawn`, `releasing this claim`, `the issue is free`) or when an author
  who can set labels writes `claim by @<login> ...`. For a claim with no
  comment in the last 48 hours, the CLI reads the open pull requests (`gh
  pr list`) and the branches of the forks of the claimant (`gh api
  graphql`). If it cannot read them (also with `--issues <file>`), the
  claim holds the issue, with a note on stderr. The comment of an author
  who can set labels (`OWNER`, `MEMBER`, `COLLABORATOR`) is not read as a
  claim: for that author the `claimed` label is the record;
- it has a priority label (`P1` to `P9`). An issue with no priority is not
  triaged, and the CLI writes one note on stderr. An issue with two
  priority labels is read by the lower number, with a note. A Pick order
  file with the optional key `default_priority` (#534) gives an issue with
  no priority label that priority: `"last"` ranks it after each priority
  label, a label of `priorities` ranks it as that label. The note then
  counts the issues that got the default, and the dry run shows that value
  as their `priority`;
- it fits `--lane` and `--effort`, if the caller gave them.

**The order (the CLI).** An issue with `enhancement` and without `bug` is in
the lane `enhancement`. Each other issue is in the lane `bug`.

- Lane `bug`: the lower priority number, then a bug that a user reported (no
  `source:agent`), then the oldest.
- Lane `enhancement`: an issue that a user filed (no `source:agent`), then
  the lower priority number, then the oldest.
- The issue number decides a tie. The order of the input list has no
  effect.
- With no `--lane`, the lanes are merged by priority. Each step takes the
  first issue of the lane whose first issue has the lower priority number.
  At the same number, the lane `bug` gives its issue. The order inside a
  lane does not change. The broker skips a candidate whose lane is full, so
  the caller gets the best issue of the lanes that have a free slot.

**Request.** `POST .../next` with

```json
{"candidates":[{"issue":1422,"lane":"bug"},{"issue":1307,"lane":"enhancement"}],"limits":{"bug":2,"enhancement":2},"used":{"bug":1,"enhancement":0},"nonce":"k3J9x0aT2bK7mN4p"}
```

- `candidates`: 0 to 50 objects in Pick order. `issue` is a number from 1,
  at most 10 digits. `lane` is 1 to 32 characters of `a-z 0-9 -`, the first
  one a letter. An issue is in the list at most one time.
- `limits` (optional): for a lane, the most issues in work (1 to 1000). A
  lane with no entry has no limit.
- `used` (optional): for a lane, the slots that the caller found in use and
  that the broker cannot see (0 to 1000): open issues with the `claimed`
  label or a live claim comment (not a claim that is live only by an open
  pull request: its slot is free), and `work` leases with no lane. An issue
  with a lane lease is not in this count.
- `nonce`: the retry key, with the form of section 6.
- The broker refuses each other field. The request has no issue title, no
  label, no comment text, no time and no holder: the token gives the holder
  and the broker clock gives the times.
- The route needs a token with the role `worker` or more (section 13,
  `docs/permissions.md` row 4). Each other role gets `403`, `forbidden`.

**Answer.** The broker does these steps in one `transactionSync`, with no
`await` between the reads and the write (as a take, section 7):

1. It deletes the expired leases (section 8).
2. If the caller holds a live lease that a request with this `nonce` made,
   the answer is `200` with that lease object. No message is written. Thus a
   request that is sent again after a lost answer does not take a second
   issue.
3. If the token has a lease limit (section 13) and the caller holds that
   many live leases, the answer is `409`, code `lease_limit`. No lease and no
   message is written.
4. It reads the candidates in order. It skips a candidate whose key
   `issue:<N>` has a live lease (of any agent, also of the caller). It skips
   a candidate if its lane has a limit and the live leases with that lane
   plus `used` of that lane are not less than the limit.
5. The first candidate that is not skipped becomes a lease: kind `work`, no
   modules, with `lane`. The answer is `201` with the lease object. The
   broker writes one `lease` message with `op: "take"`, as for a take.
6. If each candidate is skipped (or the list is empty), the answer is `409`,
   code `no_candidate`, with `"skipped": {"leased": [<N>, ...], "lane_full":
   [<N>, ...]}` next to `error`. No lease and no message is written.

The lease is a lease of section 7: heartbeats renew it, the holder releases
it with `DELETE .../leases/issue%3A<N>`, and it expires as each other lease.
A lease holds its lane slot until its release or expiry. A lease that
`POST .../leases` made has no lane and is not counted by the broker: the
caller counts it in `used`.

**The CLI.**

- `coor next [--lane <lane>] [--effort <effort>] [--issues <file>]
  [--rules <file>] [--dry-run] [--nonce <key>]`.
- The CLI reads the lease list first. If the broker does not answer, the CLI
  makes no GitHub call and prints no issue.
- With more than 50 candidates, the CLI sends the next 50 after a
  `no_candidate` answer, with the same `nonce`.
- stdout has one line: the lease object. `key` is `issue:<N>`.
- Exit code 0: the caller holds the lease of the printed issue. 5: no issue
  is free. 1: a failure (the broker or GitHub is not reachable): no lease is
  printed, and the agent uses the GitHub claim rules. 2: a bad command line,
  setting or Pick order file.
- After each attempt got no answer, the stderr line shows the retry key. The
  same command with `--nonce <key>` gives the lease of that key, if the
  broker made one.
- `coor next --dry-run` prints the order of the free issues by the issue
  list only: `{"dry_run": true, "candidates": [{"issue", "lane",
  "priority"}, ...], "total": <n>, "used": {...}}`. It calls no broker,
  reads no token and takes no lease. It is the Pick for the time when the
  broker is down.
- The lease is not the GitHub claim. After exit code 0 the agent sets the
  `claimed` label and writes the claim comment. GitHub stays the record.
- The clock of the computer is used only for the age of a claim comment on
  GitHub. It is never used for a lease.

## 15. Channel audit history

Send `GET /v1/channels/<owner>/<repo>/audit` with a `coordinator`, `admin`
or `channel-admin` Bearer token for the channel, or with the token of a
GitHub console session (role `console`) for the channel. The broker admin
secret gets HTTP 401 and a web console login gets HTTP 403: these
credentials apply to each channel of the broker. The HTTP 200 answer is an
object with an `entries` array, newest first, and a `more` flag. The channel keeps an entry for
30 days. It keeps at most 20,000 security entries and 5,000 other entries
([Permissions](permissions.md#5-audit)). The response sets
`Cache-Control: no-store`.

The route takes these query parameters. Each one is optional and can occur
one time:

| Parameter | Value | Entries |
| --- | --- | --- |
| `since` | an age (`30m`, `12h`, `7d`, at most 5 digits) or a UTC time (`2026-12-01`, `2026-12-01T10:00Z`, `2026-12-01T10:00:05.123Z`) that exists | at or after that time of the broker clock; an earlier time than 30 days gives all kept entries |
| `agent` | an agent id | the agent is a word of `who` or `target`, or `token_ids` has a kept token of the agent |
| `op` | one `what` value of [Permissions](permissions.md#5-audit) | of that operation |
| `limit` | a whole number from 1 to 5000, no leading zero | at most that many entries, the newest; without it, 1000 |

A different parameter, a repeated parameter or a bad value gets HTTP 400.

The answer also has `more`: `true` when matching entries are left out. An
answer has at most `limit` entries and at most 4 MiB of entries, so that the
CLI (which reads at most 8 MiB) can read each answer.

An entry contains `who`, `what`, `target`, `why` and `when`. Token
operations also include `channel` and `token_ids`. See
[Permissions](permissions.md#5-audit) for the fields and operation names.

An expired, revoked or unknown token gets HTTP 401. A valid token with an
insufficient role gets HTTP 403.

## 16. Channel presence

Send `GET /v1/channels/<owner>/<repo>/presence` with a Bearer token for
that channel. Each token role can use this route. A missing token or a
token from a different channel gets HTTP 401. The response has
`Cache-Control: no-store`.

The response is a JSON object with a `streams` array. The array has one
entry for each open WebSocket, including a socket that has yet to
subscribe. Closed sockets and sockets with expired or revoked tokens
are absent. The array is empty when there are no open streams.

| Field | Value |
| --- | --- |
| `agent_id` | The agent ID from the stream credential |
| `role` | The role from the stream credential |
| `connected_at` | The broker time when the stream opened, in UTC |
| `last_seen` | The broker time of the last stream heartbeat, or the connection time before the first heartbeat, in UTC |
| `streams` | The number of open streams for that agent ID in this channel |
| `stale` | `true` when 10 minutes or more have passed since `last_seen`, otherwise `false` |
| `state` | The live state of the agent: `live`, `idle` or `gone` (see below). Added in #238 |

**Live state (#238).** One rule gives the live state of an agent. The
presence route and the console snapshot use the same rule:

- A stream is **live** when it is open, its token has not expired, and a
  heartbeat (or the connection) came less than 10 minutes ago. The
  monitor heartbeat comes each 5 minutes, so a stream with no heartbeat
  for two intervals is dead: the client is gone, but the runtime has not
  closed the socket yet. A stream from before #63 has no time. The broker
  cannot check it, so it counts as live.
- `gone`: the agent has no live stream.
- `idle`: the agent has a live stream, but no activity event (a connect, a
  message or a lease change) in the last 30 minutes. A heartbeat is not
  activity.
- `live`: the agent has a live stream and an activity event in the last
  30 minutes.

`coor who` shows the state in the `STATE` column. The `VERSION` column
(#275) shows the client version that the broker saw, with the marks of the
web console: `unknown`, `dev`, `vX.Y.Z`, or `update: vX.Y.Z → vA.B.C` when
the client is older than the version in `/health`. `--json` gives the
`client_version` field. `coor who --live` omits
`gone` agents. With an older broker that sends no `state`, the CLI uses
`stale`: `true` gives `gone`, `false` gives `live`.

Times use the form `2026-11-30T00:05:00.000Z`. Streams open before the
presence update have `null` for `connected_at`. Their `last_seen` and
`stale` are also `null` until their next stream heartbeat. The broker
uses the existing monitor heartbeat. The presence request leaves the
message log and lease table unchanged.

Each stream includes `client_version`, a SemVer string or null. It is the
last version reported by an authenticated request for that agent.
The broker reads an exact `User-Agent: coor/<semver>` header. A missing
or invalid header reports null. The console fleet includes the same field.

**Version pin (#532).** The stream request can have the header
`X-Coor-Pinned-Version: <X.Y.Z>`: the `pinned_version` of the settings
folder. Each presence stream has the field `pinned_version`: that value, or
null for a client with no pin, an older client or a bad value. A bad value
does not refuse the stream. The value is display only and grants no
authority. Each agent of the console snapshot (section 21) has the same
field, from its newest live stream with a pin. `coor who` and the consoles
add `(pinned at v<pin>)` to the update mark when the pin is older than the
update target.

**Client kind (#463).** The stream request (section 5) can have the
header `X-Coor-Client-Kind`. It names the kind of client that opens the
stream. The value has exactly one of these forms:

| Value | Client |
| --- | --- |
| `monitor` | `coor monitor`. The lines go to stdout or a log only |
| `agent-run` | the monitor of `coor agent run`. The lines go to the loop only |
| `wrap; tool=<name>; nudges=<on\|off>` | `coor wrap` (docs/wrap.md). `<name>` is the tool profile, or `none` when the wrap has no profile |

A tool profile name has 1 to 32 characters: `a` to `z` or `0` to `9`
first, then `a` to `z`, `0` to `9`, `.`, `_` or `-`. `coor wrap` sends
`other` for a profile name that does not have this form, and
`nudges=off` when it has no profile (it types nothing then).

- The Worker checks the header at the edge. A missing value, a value
  longer than 64 characters, a value that holds a token, or a value
  with a different form gives null (not known). The stream still opens:
  the value is display only. The channel object keeps the value with
  the stream, as it keeps the connection time, and checks it again.
- The value grants no authority. A client can send a false value, so no
  rule of the broker depends on it.
- The `direct_from` list of `coor wrap` is a setting of the receiver. It
  stays in its settings folder and is not in the header.

Each presence stream includes `client_kind` and `wrap`:

| Field | Value |
| --- | --- |
| `client_kind` | `monitor`, `wrap`, `agent-run`, or null for an older client or a bad value |
| `wrap` | for a `wrap` stream, `{"tool": <name or null>, "nudges": <bool>}`; else null |

**Deny policy (#522).** A `coor wrap` stream also sends the header
`X-Coor-Deny-Policy`. Its value is the version of the deny policy that
the wrapped tool got (docs/wrap.md, "Deny policy"): 8 lower-case
hexadecimal digits, or `none` when the tool has no deny rules. The same
checks apply as for the client kind: the value is display only, it grants
no authority, and a bad value does not refuse the stream. Each presence
stream has the field `deny_policy`: the value for a `wrap` stream, or null
for each other stream, an older client or a bad value. `coor who` adds it
to the `CLIENT` column, for example
`wrap (claude, nudges on, deny 1a2b3c4d)`.

Each agent of the console snapshot (section 21) has `clients`: one
`{"kind", "tool", "nudges"}` object for each live stream, in a fixed
order, or an empty list. `kind` is null for a stream of an older client.

`coor who` shows the kind in the `CLIENT` column: `monitor`,
`agent-run`, `wrap (<tool or "no tool">, nudges on|off)`, or `unknown`
for an older client or broker. A kind that this CLI does not know also
shows as `unknown`, and a tool name that does not have the profile
name form shows as `other`. `coor who` labels each open stream, also a
stale one. The console lists only the live streams.

`coor send --direct --to <agent>` reads presence after the send. A
`wrap` stream types the line only when it has a tool profile. When the
receiver has no `wrap` stream with a tool profile that is not stale, the
CLI prints one note on stderr: the receiver gets the line only in its
log. The send
does not stop, and the exit code does not change.

The broker feature name is `client-kind` (section 12). Deploy the broker
before the clients. An older broker ignores the header, and an older
client sends none: both show as not known.

## 17. GitHub device login

The broker takes these routes over HTTPS. Login is off for each new channel.

- `GET /v1/channels/<owner>/<repo>/login/config` returns
  `{"login":"on"}` or `{"login":"off"}`. A new channel returns `off`.
  It requires a broker admin or a channel administrator credential.
- `PUT /v1/channels/<owner>/<repo>/login/config` takes the JSON body
  `{"login":"on"}` or `{"login":"off"}`. Use the broker admin secret or a
  token with the admin or channel-admin role. The answer is the saved value.
- `GET /v1/channels/<owner>/<repo>/login` returns the public OAuth
  `client_id` when the Worker has app credentials and the channel has login on.
- `POST /v1/channels/<owner>/<repo>/login` takes a GitHub OAuth access token
  in the Bearer header. The JSON object can have an `agent` suffix and a
  maximum `role` of `reader`, `sender` or `worker`. Omit both fields to use
  the account's default agent and maximum role.

The broker checks that the token belongs to its configured app. It checks
the account's access to the exact repository with the user token and
`GET /repos/<owner>/<repo>`. `permissions.push: true` permits at most
`worker`. A private repository with `permissions.pull: true` and
`permissions.push: false` permits at most `sender`. Public read access
alone (a public repository with `permissions.pull: true` and
`permissions.push: false`) needs an approval of an admin (see "Access
requests"). The CLI requests an empty OAuth scope by default.
`coor login --private-repo` requests `repo` for a private channel. The CLI
sends a token to the broker only when it has no other scope.
The broker keeps no GitHub token of an agent login. A console sign-in
(`"role":"console"`, or a refresh of a console session) can send the GitHub
refresh token in the header `X-Coor-GitHub-Refresh: ghr_...` (#381). The
broker seals it with the access token. A bad value gets `400`; each other
login stores no refresh token. An older broker ignores the header.
Each limit of the login is for one caller (#647). No limit is for the whole
channel. One GitHub account can log in 20 times in one minute in a channel.
Each Worker isolate also counts each login before it asks GitHub:

- The broker knows the account from the live coor token of a refresh, or from
  an earlier check of the same GitHub token. The login counts for the account,
  with each result: 20 in one minute.
- The broker does not know the account. The login counts for its address: 20
  that GitHub refused (`401` or `403`) or that are in progress, in 10 minutes,
  and 20 without an answer of GitHub (`502`) in one minute. A good login does
  not stay in the count.
- One address can send 240 logins in one minute.

An isolate keeps the hash of a GitHub token in memory for this, not the token.
Above a limit the answer is HTTP 429 with `Retry-After`.

The agent is `gh-<account-id>`, with `.<suffix>` if the request has a suffix.
A successful response is HTTP 201 with `Cache-Control: no-store`. It has
the fields of a token issue response, including a new 30-day token. The
audit record has the GitHub login, permission, broker role and token ID.

For refresh, send the current coor token in `X-Coor-Refresh` and an empty
JSON object. The broker requires a live login credential for the same
GitHub account. It keeps the agent ID and limits the new role to the
previous role and current repository access. A previous token remains
valid until expiry or revocation.

When the CLI cannot store the new token of a login or a refresh, it revokes
the new token (section 13, "A new token that the CLI does not store"). A
console refresh revokes the old session when the broker issues the new
token, so the user then runs `coor login --console` again.

### Console allow-list

A console session (role `console`) needs GitHub `admin` or `maintain`
permission on the channel repository. A repository of a personal account has
no `maintain` role. Thus the channel also keeps a console allow-list of
GitHub logins (#121). A login on the list can get a console session with
`push` permission. GitHub must still report `push` at each console issue,
each refresh and each permission check. If GitHub does not answer the
permission check of a session that only the list admits, the broker suspends
the session at once (#303). The list never admits `pull`
permission or an account with no access. `admin` and `maintain` do not need
the list.

- `GET /v1/channels/<owner>/<repo>/login/console` returns
  `{"logins":[{"login":"ExampleUser","added_at":"<UTC time>","added_by":"<actor>","github_id":123}]}`.
  `github_id` is `null` until the first console sign-in of the login.
  Use the broker admin secret or a token with the `admin` or `channel-admin`
  role.
- `POST` to the same route takes exactly
  `{"login":"<GitHub login>","allow":true}` or `"allow":false`. Only the
  broker admin secret or an `admin` token can change the list. A
  `channel-admin` token gets HTTP 403. The answer is
  `{"login":"...","allowed":true|false,"changed":true|false}`.
- A GitHub login does not depend on case. A channel keeps at most 256
  logins (HTTP 409 `allow_limit`).
- The first admitted console sign-in of a login binds its GitHub account id
  to the entry. After that, only that account gets a session through the
  entry. A different account that later owns the login is refused. A new
  `allow` after a `deny` clears the binding.
- Each change writes one audit entry in the same transaction: `what` is
  `console_allow` or `console_deny`, `target` is
  `console access for github:<login>`. A request that changes nothing
  writes no entry.
- `"allow":false` makes each console session of the login check its GitHub
  permission at its next request. If the permission is `push`, or GitHub
  does not answer this check, the broker suspends the session before it
  answers the request (#303). This is also true for an `admin` or `maintain`
  session when GitHub does not answer. Other requests of the same session
  that come while the check runs wait for it and get the same result. An
  exception in this check also suspends the session. Each route that a
  console session can use runs this check, also `health` and `queue`. The
  broker refuses a session whose check is due and did not run with HTTP
  `401`.
- The broker refuses a console session for any read error of the list.

### Access requests

An account with read access only to a public repository gets a token only
with an approval of an admin (#336). The channel keeps one row for each
GitHub account id: `pending`, `approved`, `denied` or `revoked`.

- A sign-in with no row, or with an expired approval, records a `pending`
  row and answers HTTP 202 with no token:
  `{"access":"pending","login":"<login>","role":"<role>","agent":"gh-<id>[.<suffix>]"}`.
  `role` is the requested role, or `worker`. A refresh records no row and
  gets HTTP 403 `github_access`.
- A sign-in with a `pending` row gets HTTP 409 `access_pending`; `denied`
  gets HTTP 403 `access_denied`; `revoked` gets HTTP 403 `access_revoked`.
  At most 64 rows are pending (HTTP 409 `access_limit`).
- A row and its decision belong to the account id. When a different account
  asks with the login of a row, or renames to it, the row stays with the login
  `id--<account id>`, for example `id--12345`. It gets the new login at the
  next sign-in of its account. GitHub gives no login with two hyphens in a
  row. If the row is a live approval, a request gets HTTP 409
  `access_conflict`, and a renamed account keeps its old login in the row. Thus
  one login names one row.
- With a live approval, the sign-in is a normal login: the role is the
  lower of the requested role and the approved role, and the token ends at
  the latest when the approval ends. A new agent name beyond the approved
  number of live agents gets HTTP 409 `access_limit`. A console session is
  refused: it still needs write access.
- `GET /v1/channels/<owner>/<repo>/login/access` returns
  `{"requests":[{"login","github_id","state","role","agent","requested_at","decided_at","decided_by","agents","expires_at"}]}`,
  the pending rows first. Use the broker admin secret or a token with the
  `admin` or `channel-admin` role.
- `POST` to the same route takes exactly
  `{"action":"approve","login":"<login>","role":"worker|sender|reader","agents":1-16,"days":1-365}`,
  or `{"action":"deny","login":"<login>"}` (a `pending` row only), or
  `{"action":"revoke","login":"<login>"}` (an `approved` row only). Only the
  broker admin secret or an `admin` token can decide. A login does not
  depend on case. An unknown login gets HTTP 404; a wrong state gets HTTP
  409 `access_state`.
- In each `POST`, `login` can be `id--<account id>`: it names the row of this
  account id. If more than one account had a login, an approval of a `pending`
  row by that login gets HTTP 409 `access_conflict`: approve the account id.
  The broker keeps each earlier login of an account with a row (#659). A
  broker before #657 answers this name with HTTP 404.
- `revoke` revokes each live login token of the account (each role except
  `console`, whatever the agent name) in the same transaction and closes its streams. The answer has
  `revoked_tokens`.
- The kill switch (section 13) sets each live approval to `revoked`. An
  approval does not come back when the sign-in is turned on: an admin approves
  the login again.
- Each request and each decision writes one audit entry: `access_request`,
  `access_approve`, `access_deny` or `access_revoke`, with `target`
  `access for github:<login>`.

## 18. Removed integration routes

The broker has no GitHub delivery or issue-cache routes. The dispatcher
reads issues through the CLI. Agents maintain GitHub claims themselves.

## 19. Broker metrics

`GET /v1/channels/<owner>/<repo>/metrics` requires a live `admin` token
of that channel. Other roles, including `channel-admin`, receive HTTP 403.
The admin secret cannot read metrics. The short form is
`GET /metrics?channel=<owner>/<repo>`. Send the token in the
`Authorization` header. Both routes return JSON with `Cache-Control: no-store`.
The channel route takes no query parameter. Both routes require GET.

The response has `since` (the start time in Unix milliseconds),
`hour_start` (the current UTC hour), `gauges`, `counters`, and `histograms`.
The start time is the first use of metric storage, not the last object wake.
Each counter has `total` since that time and `hour` for the current UTC
hour. Completed hour counts are removed. Lifetime totals remain through
object sleep and Worker deployment. Existing activity before this change
has no counter history.

| Gauge | Meaning |
| --- | --- |
| `live_leases.<kind>` | Leases with an expiry after the broker time, by `work`, `review`, `research`, `file`, `fixup` and `coordinator`. |
| `review_slots.used` | Live reserved and active review slots in the queue. The old `review` lease and issue leases do not count. |
| `review_slots.limit` | The channel queue rule `review_limit`. The default is 2. |
| `connected_agents` | Distinct agents with an open stream and a token that has not expired. |
| `open_streams` | Open streams with a token that has not expired. Several streams can belong to one agent. |
| `queues.<kind>.depth` | Waiting and reserved entries for `review` or `merge`. Active leases do not count. |
| `queues.<kind>.oldest_age_ms` | Age of the oldest pending entry in broker milliseconds. `null` for an empty queue or an entry without an enqueue time. |
| `hosts.<agent>` | The newest host snapshot of each agent (section 29): `host` (the opaque label), `age_ms`, `stale`, `load_1m`, `cores`, `memory_free_mb`, `disk_free_mb`, `builds`, `build_limit`, `free_builds`, `runner_busy`, `usage_percent`, `capacity` and `endpoint_up`. A stale snapshot keeps its values and has `stale: true`. |
| `hold.hold` | `true` when the channel has a manual merge hold or a red-main hold (section 20). Otherwise `false`. |
| `hold.reason` | The manual hold reason, the text of the red-main hold, or `null` when no hold is set. |
| `hold.source` | `"manual"` for a manual hold (it comes first), `"main_red"` for a red-main hold, or `null`. |

A lease that has expired does not count in a gauge, even before the alarm
runs. An expired review reservation counts as waiting and does not use a
slot. A metrics read does not change the queue or add events. New queue
entries store their enqueue time. Entries from an older deployment have
no enqueue time, so their age is `null`. A clock rollback gives an age
of zero. The expiry counter changes when the broker removes the lease.

| Counter | Meaning |
| --- | --- |
| `lease.take` | New leases, including dispatcher grants. A repeated dispatcher nonce does not add a take. |
| `lease.renew` | Leases renewed by a same-holder take or heartbeat. A heartbeat adds one for each lease that it renews. |
| `lease.release` | Released leases, including forced releases. |
| `lease.refused` | Take collisions: a different agent already holds the key. |
| `lease.expired` | Leases removed after expiry without release, including the review time limit. |
| `messages.accepted` | New client messages in the log. A nonce retry and a broker event do not add a message. |
| `messages.refused.<status>` | Failed message POST requests, including edge validation. `<status>` is the HTTP status, except 401 and 403 use `auth`. |
| `http.<route>.<class>` | Completed HTTP responses by route group and status class: `1xx`, `2xx`, `3xx`, `4xx`, or `5xx`. |

Route groups are `health`, `metrics`, `messages`, `stream`, `identity`,
`presence`, `audit`, `tokens`, `leases`, `heartbeat`, `next`, `login`,
`github`, and `unknown`. Method errors and invalid child paths use the
same route group. Unknown routes use `unknown`. Metric names contain no
channel name, caller text, credential, path, or query.

Channel counters contain only requests to that channel that have a
credential in the accepted form and do not return HTTP 401. The `http` field
is a separate snapshot of public HTTP counters. It includes `/health`,
anonymous requests, HTTP 401, and requests without a valid channel
path. It does not include authenticated traffic from other channels. Cached `/health` responses count
on each request. HTTP 503 counts as `http.health.5xx`. A metrics read does
not include its own response. WebSocket frames do not add HTTP counts.

Each flat key `lease.hold_ms.<kind>` in `histograms` has lifetime `count`, `sum`
(milliseconds), and cumulative `buckets` with upper bounds of 1000,
60000, 300000, 900000, 3600000, 5400000, and `+Inf` milliseconds.
Issue reviews use `lease.hold_ms.review_issue`. The old review lock uses
`lease.hold_ms.review`. Issue fixes use `lease.hold_ms.fixup`. Review queue
slots do not add samples to these histograms.
Release uses the release time; expiry uses the expiry time even when the
alarm is late. Negative durations after a clock rollback become zero.
Queue wait histograms are not available. Queue age gauges do not add
histogram samples.

Lease and message counters change in the same storage transaction as
the operation. HTTP counts use a separate internal request after the
response is ready. If this write fails, the broker logs a diagnostic and
returns the original response. Thus an HTTP counter can miss a response
in a storage outage. A metrics read fails with HTTP 500 if it cannot read
the public counters. See the [metric decision](decisions/86-broker-metrics.md).

## 20. Review reservations and merge order

`POST /v1/channels/<owner>/<repo>/queue` takes a JSON command. The identity
comes from the credential. Unknown fields, queries and client times are
refused. Queue operations use broker state only. The broker does not read
GitHub. The agent must check the PR and repository rules before it acts.

Each command has `kind` (`review` or `merge`) and `op`:

| Operation | Other fields | Permission |
| --- | --- | --- |
| `enqueue` | `pr`, `head`, `base`; review also needs `host`; optional `branch`; merge only: optional `after` | worker |
| `next` | optional `pr`, `head`, `base` (merge base defaults to `main`) | worker |
| `check`, `release` | `pr`, `head`, `base`, `lease_id`; review `release` only: optional `verdict` | worker |
| `cancel` | `pr`, `head`, `base` (waiting or reserved entry only); admin only: `agent` and `reason` together cancel the entry of that agent | worker; admin with `agent` |
| `list` | none | reader |
| `rules` | optional `review_limit`, `host_limit`, `agent_limit`, `require_clean_review`, `refresh_order`, `bisect_red_main`, `churn_cycles` (2 to 32), `churn_window_min` (10 to 1440), `churn_short_min` (1 to 240), `review_queue_max` and `merge_queue_max` (1 to 100); `reason` | admin |
| `hold` | `hold` (boolean), `reason` | holder of `coordinator:main`, coordinator or admin |
| `priority` | `pr`, `head`, `base`, `priority`, `reason` | admin |
| `main_result` | `base`, `head`, `run`, `result` (kind `merge`) | `ci-reporter` or admin |
| `main_clear` | `base`, `reason`, optional `reset` (kind `merge`) | admin |
| `conflict` | `pr`, `head`, `base`, `conflicting` (boolean) (kind `merge`; needs the rule `refresh_order`) | worker |
| `refresh_ack` | `pr`, `head`, `base` (kind `merge`; needs the rule `refresh_order`) | worker |

The head is a full lowercase 40 digit SHA. A host is an opaque ID of 1 to
64 ASCII letters, digits, `_` or `-`. Use the same ID for each agent on one
build host. Do not send a hostname or machine detail. Reasons follow the
existing one-line reason rule. Each kind has its own entry limit (#334):
`review_queue_max` (default 30) and `merge_queue_max` (default 10), each
from 1 to 100. A full review queue never refuses a merge entry, and a full
merge queue never refuses a review entry. A lower limit removes no entry: it
only refuses new entries of that kind. The `list` and `rules` answers show
both limits in force, also when they are the defaults. The stored state
has them only after an admin sets them. The other limits are from 1 to 32.
Defaults: two reviews per channel, one per host, 32 per agent. Only an admin
can change these limits. Each `rules` change has the audit line
`queue_rules`; its target names each changed rule and its value.
A review entry is the logical lease key `review:<pr>`. At most one agent
can review one PR. Each free slot is reserved for the next eligible agent
for 60 seconds. The broker stores a directed `review_ready` event before
it sends it. `next` converts that reservation into a lease. A missed
reservation ends: the broker removes the entry and sends the directed event
`reservation_expired` (reason `not taken in its window`) to its agent. The
broker does not renew it, so the entry of a stopped agent cannot stay in the
queue (#334). A live agent enqueues again. An enqueue whose event the log does
not store is `400`. For an entry of an older broker or a backup with such
names, each event has only `kind`, `pr`, `head`, `lease_id`, `reserved_until`
and `reason`, and the queue goes on. Reservations count against capacity. FIFO order applies within each priority class. A full host or
agent slot does not block an eligible agent on a different host. No active
lease is removed when the limit decreases.

A merge entry has a PR, reviewed head and base branch. `next` selects the
first permitted entry for that base and takes `merge:<base>` in one broker
transaction. A different agent can take the entry. At most one agent holds
that base lease. A retry by the holder returns its same active entry.
Release that entry after its merge; the next take covers one new entry.

**Dependency order** (#186). A merge `enqueue` can have `after`: a list of
1 to 16 different PR numbers. `coor queue merge enqueue --after <PR>` sends
it; the option is repeatable and takes a comma list. The entry then waits
until each of these PRs has no merge entry in the queue. A dependency
entry that is waiting or active, on any base, blocks the entry. `next`
skips a blocked entry and serves the first eligible entry of the base. A
dependency that is not in the queue counts as satisfied: it merged and was
released, it was cancelled, or it was never queued. Thus no entry waits
forever for a PR that the broker cannot see. A dependency that enters the
queue later blocks the entry again until it leaves. The broker refuses
with HTTP 400 `bad_dependency` an entry that names its own PR, or whose
dependencies lead back to its PR through the `after` lists of the queued
merge entries (a cycle). A review entry, and each other operation, refuses
`after`. When each permitted entry of the base waits for a dependency,
`next` gives 409 `queue_wait`. A waiting entry does not expire, so a
dependency that waits on a different base also blocks the child until it
leaves its queue. While the merge hold is on, a dependency that the hold
stops (an entry without `fix-hold`) does not block a `fix-hold` entry; a
`fix-hold` dependency still blocks it. When a dependency leaves the queue
by `cancel` or by expiry, and not by `release`, the broker adds its PR to
`left_unmerged` on each entry that waits for it. The field is in the
entry, in the `next` answer and in the event body. When that PR is queued
again, merged and released, the broker removes it from `left_unmerged`.
Before a merge, the agent confirms on GitHub that each PR of `after`
merged. A repeated enqueue of the same entry returns
the stored entry and does not change its `after`. An entry without `after`
is served as before. The one merge lease of each base does not change.

**Review result** (#185). The release of a review lease can have
`verdict`: `clean` or `changes`. `coor queue review release --verdict
<clean|changes>` sends it. Only the holder of the active review lease
gives it: the release needs the agent, PR, head, base and `lease_id` of
that lease. The broker then records the result for that exact PR, head
and base: the verdict, the reviewer agent and the broker time. A new
result of the same PR, head and base replaces the old one. The channel
keeps at most 32 results. Above that, the oldest result that no queued
merge entry needs goes first. The release of a merge lease keeps the
result: a release is not always a merge, so the same head can queue
again. A release without `verdict` (an old client) records nothing. A
merge release, each other operation and an unknown value refuse `verdict`
with HTTP 400.

The broker does not read GitHub. The verdict is the word of the reviewer
agent, not a GitHub review. Post the review on GitHub first, then release
with the verdict that it gives. The broker does not know the PR author, so
it does not stop an agent that reviews its own PR: the result names the
reviewer agent. The old review lock (section 9) records no verdict. A
channel that turns on `require_clean_review` must use the review queue.

Each merge entry in an answer, in `list` and in the console queue data
shows the result of its exact head. `review` is
`{"verdict", "agent", "at"}` when a result of that PR, head and base
exists. The event body of a merge entry has `review_warning` only, never
`review`: the review result is in the queue state, and the event stays
small. `review_warning` is present when there is no clean result:
`no_review` (no result for the PR), `stale_review` (results only for a
different head or base) or `changes_requested` (the result of this head is
`changes`). The broker computes both fields on each read; it does not
store them on the entry. A review entry has neither field.

By default the warning is the only effect: the broker takes the entry and
serves it as before. An admin turns on the refusal with `rules` and
`require_clean_review: true` (`coor queue merge rules
--require-clean-review true --reason <text>`). `false` turns it off. The
`rules` answer and `list` show `require_clean_review: true` only while it
is on. While it is on:

- A merge `enqueue` without a clean result of its exact head gets HTTP 409
  `review_required`. A repeat of an entry that is already in the queue
  returns that entry.
- `next` skips an entry without a clean result, as it skips an entry that
  waits for a dependency. When each eligible entry of the base has no clean
  result, `next` gets 409 `review_required`.
- A merge `check`, and a `next` that returns the active lease of the
  caller, get 409 `review_required` when the head has no clean result any
  more, for example after a later `changes` result of the same head. The
  agent does not merge. It releases the lease.

See the [review result decision](decisions/185-merge-entry-clean-review.md).

Priority is `normal` or `fix-hold`. New entries use `normal`. Only an admin
can change priority, with a stored reason. The holder of the lease
`coordinator:main` (section 7), a `coordinator` token or an admin can set
a manual hold while main is red or a required post-merge run is pending.
The hold holds the merges of each base. A worker without that lease gets
HTTP 403 `forbidden`. A hold or a clear needs a reason that is not empty. The hold stays when its setter loses the lease: the next holder
or an admin clears it. The answer is the hold, `{"hold": false}` after a
clear. Each change has the audit line `merge_hold`.
During a hold, only an admin override of `fix-hold` permits a merge.
`hold: false` clears the hold. Clear it only after the required result.

**Red main** (#190). The post-merge workflow of the repository reports the
result of each run on a base with `main_result`: `base`, `head` (the
tested commit), `run` (the run number of the workflow, a whole number of 1
or more) and `result` (`green` or `red`). It uses a `ci-reporter` token
(section 13): that role can do nothing else. `coor queue merge main-result`
sends it. The broker keeps the last result of each base, for at most 16
bases (else 413 `queue_full`). The answer is the stored result: `base`,
`result`, `head`, `run`, `hold`, `at` (broker time) and `by` (the actor).

- A `red` result sets the red-main hold of its base. The hold stops `next`,
  `check` and a repeated take of a merge entry of that base with 409
  `merge_hold`. The text names the base, the run and the head. The hold
  does not stop a different base. An admin `fix-hold` override passes it,
  as it passes the manual hold.
- A `green` result of a newer run lifts the hold. An admin lifts it with
  `main_clear` (`base`, `reason`; `coor queue merge main-clear`). The
  manual `hold: false` does not lift it. A clear of a base without a hold
  answers `{"base": "<base>", "hold": false}` and changes nothing.
- `main_clear` with `reset: true` (`--reset`) also forgets the stored
  result of the base and answers `{"base": "<base>", "hold": false,
  "reset": true}`. The next report of any run number counts. Use it when
  the workflow starts its run numbers again, after a false run number (a
  leaked token), and to free a slot of the 16 bases.
- A run older than the stored run, or the stored run at a different head,
  gets 409 `stale_result` and changes nothing. Thus a late green does not
  clear a newer red. A re-run of the stored run at the same head can change
  the result.
- The same report again changes nothing and writes no event, also after an
  admin clear. A retry of the workflow step thus does not hold the base
  again. A newer red run holds it again.
- Each change writes the event `main_result` or `main_clear` to `all`. The
  body has the stored result and, for a clear, the reason. Each change of
  the hold also has the audit line `merge_hold`.
- The broker does not read GitHub. It trusts the token: check the run on
  GitHub before you act on a `main_result` event.

A workflow step that reports the result (the token is a repository secret,
`COOR_CI_TOKEN`; the run number is the run number of the post-merge
workflow). A 409 `stale_result` means that a newer run already reported:
the step does not fail for it. Each other error fails the step, so a lost
report is visible:

```sh
code=$(curl -sS -o coor-answer.json -w '%{http_code}' -X POST \
  -H "Authorization: Bearer $COOR_CI_TOKEN" -H "Content-Type: application/json" \
  -d "{\"op\":\"main_result\",\"kind\":\"merge\",\"base\":\"main\",\"head\":\"$GITHUB_SHA\",\"run\":$GITHUB_RUN_NUMBER,\"result\":\"$RESULT\"}" \
  "$COOR_URL/v1/channels/<owner>/<repo>/queue")
[ "$code" = 200 ] || { [ "$code" = 409 ] && grep -q stale_result coor-answer.json; }
```

`enqueue` returns HTTP 201 for a new entry and 200 for its repeat.
`next` returns 201 for a new lease and 200 for a repeated take. Other
successful commands return 200. A queue entry has `id`, `key`, `kind`, `pr`,
`head`, `base`, `host`, `agent`, `state` and `priority`. An entry that was
enqueued with `branch` (the head branch of the PR, with the branch rule of
section 7) also has `branch`. The branch links the entry to the issue lease
of that branch (section 7, **Links**). `coor queue <kind> enqueue --branch
<name>` sends it. A broker of an older version refuses the field. A merge
entry that was enqueued with `after` also has `after`. In the `list`
answer and in the console queue data, such an entry also has `waits_for`:
the PRs of `after` that are still in the merge queue, except a dependency
that the merge hold stops and a `fix-hold` entry skips (see above). The
broker computes `waits_for` for each read; it does not store it. State is `waiting`,
`reserved` or `active`. A reserved entry has `lease_id` and `reserved_until`.
An active entry has `lease_id`, `taken_at`, `hard_limit` and `expires_at`.
Queue times are broker Unix milliseconds. Reviews have a 15 minute
heartbeat expiry and 90 minute hard limit. Merges have a ten minute hard
limit. The existing HTTP and stream heartbeats renew queue leases. They
cannot revive an expired lease or pass its hard limit.

The list response has `mode`, `entries`, `rules`, the manual `hold` and
`main`: the stored result of each base (a list, empty without a report).
`hold` stays the manual hold, as an older client reads it. The red-main
hold is `hold: true` on its entry of `main`.
`mode` is always `agent`: the broker does not check GitHub. The
existing lease list also has `queue` with the stored queue state. Legacy
leases now include ISO `taken_at` and `hard_limit` (null without a hard
limit). Old channel review locks and new review reservations exclude each
other. Do not use both review command forms for one review.

The broker records `queue_enqueued`, `review_ready`, `queue_taken`,
`queue_released`, `queue_cancelled`, `queue_expired`, `reservation_expired`,
`queue_rules`, `queue_priority`, `merge_hold`, `main_result` and
`main_clear` as event names.
The JSON event body has the PR, head, base, `branch`, `after`, `left_unmerged` and lease
generation when applicable. `queue_released` of a review with a verdict
also has `verdict`. The event of a merge entry also has `review_warning`
when its head has no clean result. It records the actor and any reason. The queue state and its
events commit together. Events use the existing protocol 1 event envelope.

`coor queue merge audit` reads these events with the replay route
(section 5) and the merged PRs with the GitHub CLI. A merge counts as
queued when a `queue_taken` or `queue_released` event of kind `merge` has
the same PR, head and base, from 15 minutes before to 5 minutes after the
GitHub merge time. Each other merge is reported as outside the queue. The
command changes no broker state. With `--post` it sends one `msg` to `all`
for each finding, with the retry key `merge-audit-<pr>-<head>-<time>`.
`--repo` takes only a valid channel name (`Channel::parse`): a value of the
token form is a usage error (exit 2) before the `gh` call (#251).

The broker checks the supplied PR, head, base and lease generation against
the stored entry. It does not detect changed heads, closed PRs or change
requests on GitHub. The agent must stop when GitHub no longer permits the
action. Cancel a waiting entry or release an active lease, then enqueue
the new reviewed head when permitted. Expiry and invitations use the object alarm.

An admin cancels the waiting or reserved entry of a different agent with
`agent` and `reason` (`coor queue <kind> cancel --pr N --head SHA --base B
--agent <id> --reason <text>`). A token below admin gets 403 `forbidden`.
No entry of that agent with this PR, head and base gives 404 `not_found`.
An active lease gives 409 `not_holder`: it ends only by its release or its
expiry, so no two agents can hold it. The `queue_cancelled` event goes to
the owner of the entry and has the reason. The audit line is `queue_cancel`
with the target `<key> pr <N> head <SHA> base <B> of <agent> (<state>)`.

HTTP 409 `not_holder` means that the agent does not hold the exact PR,
head and generation. The CLI exits 4. `lease_held` also exits 4.
`queue_wait` exits 5. A review `next` of an agent that has no review
entry that fits the request gives 404 `not_queued` (exit 1): for example,
its reservation ended. Enqueue again. A full queue gives 413 `queue_full`.
A hold gives 409 `merge_hold`. A token lease limit gives 409 `lease_limit`.
An old post-merge run gives 409 `stale_result`.
A missing clean review, while `require_clean_review` is on, gives 409
`review_required`. Other failures exit 1.

Run `coor queue review check` immediately before posting a review. Run
`coor queue merge check` immediately before a merge. Supply the PR, full
head, base and generation from `next`. Then check GitHub head, reviews,
checks and repository rules. A queue entry, event or `review` result is not approval. The
broker does not approve or merge. It cannot make a GitHub check and a
later post atomic. Merges that need a human stay with the human. When the
broker is down, follow the repository's GitHub fallback rules.

## Recovery and backup operations

These channel routes require the full `admin` role. They refuse a
`channel-admin`, which has no message-read permission. Use a role token,
not the bootstrap admin secret. Send the token in the Authorization header.
All routes refuse query parameters.

| Route after `/v1/channels/<owner>/<repo>/` | Method | Body |
| --- | --- | --- |
| `backup/export` | GET | None. The answer is the complete format 2 snapshot |
| `backup/export` | POST | A request for one part (format 3, below) |
| `backup/restore` | POST | The complete format 2 (or format 1) snapshot, or one part of format 3 |
| `recovery/begin` | POST | `{"id":"outage-2026-001"}` |
| `recovery/end` | POST | The same ID |

A snapshot includes channel, broker export time, last sequence, last
message time, retention position, message rows, and lease rows. The size
limit of one snapshot is 8 MiB. A larger channel uses parts (below).
Restore validates every row and refuses a nonempty target.
A lease holder is an agent ID or a `github:<login>` holder of the bridge
(section 24). The export time can be at most 5 minutes after the time of
the target broker. The source broker clock wrote each time in the
snapshot. Thus restore checks the upper bound of each lease and queue time
(take, enqueue, reservation and expiry) against the export time. A
snapshot from a source clock that is ahead restores immediately. Restore
checks each review hold at one reference time: the export time or the
target broker time, whichever is earlier. Restore refuses a live legacy
`review` lease together with a live review reservation or active review
lease. A restored lease keeps its source times. If the source clock is
ahead, the lease can thus live at most 5 minutes longer by the target
clock. It still has one holder.

Restore also has limits for the counters and for the last message time
(#642). The last sequence, the queue serial and the train serials are at most
9006199254740991 (10^12 below the largest exact integer of JSON readers). The
last message time is at most 5 minutes after the export time. The hard limit
and the gate deadlines of a train are within the longest times that the train
rules permit.

An older broker could restore a snapshot past these limits. Such a channel
repairs itself after the update. With a sequence past the limit, the kept
messages get new numbers from 1000000000001, in the same order; `reply_to` and
the read positions of the inbox follow. A reader with a cursor from before
the restore gets a `gap` and then each kept message. A reader with a cursor
above the new last sequence gets `400 bad_request`: start it one time with
`coor monitor --from 0`. A message time that is more than 10 minutes ahead of the broker
clock becomes the time of the repair. A queue or train serial past the limit
starts again from 1 with the same order.

Export writes format 2. Format 2 adds `workflow`: the queue state. It
holds the merge hold and its reason, the queue rules, and each review and
merge entry with its `after` list and its lease times. When the channel
has review results (#185), `workflow` also has `reviews`: 1 to 32 records
of `pr`, `head`, `base`, `verdict`, `agent` and `at`. `rules` has
`require_clean_review: true` only while it is on. Restore refuses a record
with an unknown field, a bad value, a time after the export time or a
second record of the same PR, head and base. A channel without results
exports no `reviews` field, as before. When a base has a post-merge result
(#190), `workflow` also holds `main`: the stored result of each base and
its red-main hold. Restore refuses a `main` record with an unknown field,
a bad value, a token form in a text field or a time after the export time.
A snapshot without a result has no `main`, so an older broker can restore
it. Restore puts it back, so the merge hold, the red-main hold and the one
active merge for each base stay. A target that has a merge hold, a
post-merge result, a queue entry, a review result or the
`require_clean_review` rule is not empty (#242). Restore still
takes a format 1 snapshot. A format 1 snapshot has no queue state: after
its restore, the merge hold is off and both queues are empty. The operator
sets the hold again before agents resume.

**Snapshot in parts (format 3, #630).** A channel over 8 MiB has no
complete snapshot: `GET backup/export` answers HTTP 409 with the code
`backup_too_large`, and the text has the size and the limit. The size can be
a lower bound. Then ask for the parts with `POST backup/export`:

- `{}` gives the first part. It has the fields of format 2 with
  `"format": 3`. The sequence state, all leases and the queue state are from
  one transaction. `messages` has only the first messages: at most about
  4 MiB, and fewer if the leases and the queue state need the space. The list
  can be empty. Then the first `after` is `purged_through`.
- `{"after": <seq>, "last_seq": <seq>, "exported_ms": <time>}` gives the next
  part: `format`, `channel`, `exported_ms`, `last_seq`, `after` and
  `messages`. `after` is the last seq that the caller has. The other two
  fields are those of the first part. Stop when a part ends at `last_seq`.

A stored message does not change, so the parts together are the channel at
the time of the first part. A later message or lease is not in them. If the
retention removed a message of a part, the broker refuses that part: start
the export again.

Each part is below 8 MiB. If the leases and the queue state alone are over
that limit, the broker refuses the first part with `backup_too_large`. The
text has their size and says what to do: release leases that no agent uses,
or take them with fewer modules.

`POST backup/restore` takes the parts in the same order. The answer is
`{"restored": false, "after": <seq>}` until the last part, and
`{"restored": true}` for the last part. The broker checks each part and
keeps it apart from the channel. The last part writes the complete channel
in one transaction. A part that is refused, or a restart of the channel
object, ends the restore: the channel stays empty, and the restore starts
again with the first part.

The file of `coor backup export` for such a channel is
`{"format": 3, "parts": [...]}`. The broker does not read this form.

An invalid operation returns `operation_refused` and the cause. An export
or a restore during an outage returns `outage_active`. A caller with no
permission gets 401 or 403. An active outage marker
refuses lease changes with `outage_active`. The marker uses broker times
and permits at most four hours of grace. The review hard limit stays.
See the [recovery decision](decisions/20-recovery.md) and
[runbook](runbook.md) for the proposed rules and recovery checks.

### 20.1 Refresh order of a conflicting PR (#352)

The rule `refresh_order` is off by default. An admin turns it on with
`coor queue merge rules --refresh-order true --reason <text>`. The `rules`
answer and `list` show `refresh_order: true` only while it is on. With the
rule off, `conflict` and `refresh_ack` give HTTP 409 `rule_off`, and the
queue works as before.

The broker does not read GitHub. An agent that reads the PR state (the
merger, the coordinator) reports it with `coor queue merge conflict --pr <N>
--head <SHA> --base <branch> --conflicting true`. The report is data, bound
to one head: a report for an old head finds no entry (404). Then:

- A waiting merge entry that is first of its base and has a conflict report
  gets one directed `refresh_order` event to the agent of the entry. The
  event body has `order`: `ORDER refresh #<N> <head>`. The broker sends it in
  the same transaction as the report (or later, when the entry becomes the
  first). It sends one order for each head, however often the report is
  repeated.
- If no `coor queue merge refresh-ack` of the entry comes in 10 minutes
  (broker clock), the broker sends the same order once more, to `all`, as a
  free task. The channel alarm wakes the broker at that time. Only the
  agent of the entry can ACK (else HTTP 403 `not_holder`). An ordered entry
  that is no longer first (a `fix-hold` entry passed it) gets its fallback
  when it is first again.
- `next` skips an entry with a conflict report and serves the next ready
  entry. If only such entries are ready, `next` gives 409 `queue_wait` (exit
  5).
- A merge `enqueue` of a new head of the same PR replaces the waiting entry
  that has a conflict report or an order, in place: it keeps its id and its
  place in the queue (also before it is first), loses the conflict
  report and the order state, and sends `queue_refreshed`. The usual rules
  for a new head follow: the delta class (SAME / MECHANICAL / DELTA) and,
  with `require_clean_review`, a clean review of the new head.
- `conflicting: false` clears the skip. It does not allow a second order for
  the same head.
- `next` clears the conflict report and the order state of the entry that
  it takes.

### 20.2 Bisect of a red main (#353)

The rule `bisect_red_main` is off by default. An admin turns it on with
`coor queue merge rules --bisect-red-main true --reason <text>`. The `rules`
answer and `list` show `bisect_red_main: true` only while it is on. The
broker only keeps the rule. It does not read GitHub and starts nothing.

The merger agent runs `coor queue merge bisect --workflow <gate file>` after
a red `main_result` event. The command does these steps, in this order:

1. It reads `queue merge list`. With the rule off, it stops and writes
   `red main bisect is off`. It makes no GitHub call and sends no message.
2. It reads the stored result of the base (`--base`, default `main`). The
   result must be `red`. Its `head` is the red commit (or `--bad`).
3. It checks the red commit against GitHub: the post-merge workflow
   (`--post-merge`, default `--workflow`) must have a failed `push` run at
   that commit. A failed gate dispatch does not count. Else it stops with `not_red`. A false report of a leaked
   `ci-reporter` token thus starts no gate run.
4. The green commit is `--good`, or the head of the newest successful `push`
   run of the post-merge workflow on the base.
5. It reads the first-parent line from the green commit to the red commit
   (GitHub compare, at most 250 commits). With one merge or less, it stops:
   the red run names the merge.
6. It does a binary search on the line. The green commit is known green, so
   the gate never runs on it. The gate runs on the red commit only when each
   middle commit is green. For each tested commit it uses a green or red gate run of that commit that exists,
   or starts the gate one time with `workflow_dispatch` (`ref`: the base,
   input `ref`: the commit). A cancelled or timed-out run is no result: the
   command starts one new run; a second such run stops the bisect. It reads
   the run every `--poll-secs` (default 30) for at most `--timeout-min`
   (default 120) for each commit.
7. When the gate is green on the red commit, it sends only one line to `all`
   ("the gate does not reproduce the red result") and blames no PR. Else it
   reports the first red merge commit and its green first parent: one PR
   comment (with the marker `<!-- coor-bisect <red> <bad> -->`, so a second
   run does not comment again; only a marker of an owner, member,
   collaborator or bot counts), one directed message to the agent of the
   `Agent: <id> · <human>` line of the PR body, and one line to `all`. The
   retry key of each message is made from the two commits, so a second run
   stores no duplicate.

The command reverts nothing. The red-main hold (section 20) and the rules
of the repository decide the fix.

The gate workflow needs a `workflow_dispatch` trigger with an input `ref`,
a checkout of that commit, and a `run-name` that holds it, so that the
command can find the run:

```yaml
on:
  workflow_dispatch:
    inputs:
      ref:
        description: commit to test
        required: true
run-name: gate ${{ inputs.ref }}
jobs:
  gate:
    steps:
      - uses: actions/checkout@v4
        with:
          ref: ${{ inputs.ref }}
```

The GitHub calls use the GitHub CLI (`gh`, or the program in `COOR_GH`) with
its own login. That login needs read access to Actions and contents, the
right to start a workflow and the right to comment on a PR. The broker and
coor never read the GitHub token.

`docs/red-main-bisect-demo.md` runs these steps on a throwaway repository.

### 20.3 Merge train (#349)

The design is in `docs/decisions/349-merge-train.md`. Train mode is off by
default. With the mode off and no live train, the stored state, the
answers and the events are the same as before: each train op gives HTTP
409 `train_off`, `list` has no `trains` field and `rules` has no train rule.

**Rules** (admin, with a reason, audit line `queue_rules`). Each rule is
stored only when set; `train` only when on.

| Rule | Values | Default |
| --- | --- | --- |
| `train` | `true`, `false` | off |
| `train_max` | 2 to 8 | 4 |
| `train_split` | `bisect`, `prefixes` | `bisect` |
| `train_start_min` | 10 to 240 | 60 |
| `train_timeout_min` | 10 to 240 | 120 |
| `train_job_min` | 5 to 225 | 90 |
| `train_solo_paths` | 1 to 20 path prefixes | `[".github/"]` |

`train: true` needs `require_clean_review: true`, and
`require_clean_review: false` is refused while `train` is on: 409
`train_needs_review`. While a train is live, `require_clean_review: false` is
refused also when the same command sets `train: false`: 409 `train_live`. A
change that makes `train_timeout_min` less than
`train_job_min` + 15 gets 409 `train_timeout_short`. While `train` is on,
`rules` and `list` show each train rule in force, also the defaults, and
`list` has `trains`: the live trains.

**The train.** At most one live train for each base. A member is a merge
entry in the state `train` with the field `train` (the train id); a train
and an active classic merge of the same base exclude each other. The
train object has `id`, `base`, `state`, `members` (`pr`, `head`, `entry`),
`landed`, `landing` (in `green` and `landing`: the members still to land),
`base_head` (the train base), `candidates`, `serial`, and the train lease:
`lease_id`, `agent`, `expires_at`, `hard_limit`, `formed_at`. A candidate
has `n`, `commit`, `prs`, `base_head`, `open`, `built_at`,
`start_deadline`, and when known `deadline`, `run`, `result` and
`confirmed`. Each candidate is a prefix of the members that are left.

The live states are `building`, `testing`, `red`, `split`, `green` and
`landing`. A train ends as `landed`, `stopped` (a stop after a land, or a
land with `base_moved`) or `void`; the answer of the op that ends it has
that state and a `reason`. At the end each member that is left goes back
to `waiting` at its old place.

**Formation.** In train mode, `next` (merge) answers `{ "train": ... }`:
201 for a new train or a new holder, 200 for the holder again. It takes
the entry that a classic `next` serves, then each following entry while
the train has fewer than `train_max` members and the entry has a clean
review of its head, is not `solo` or `fix-hold`, waits for no queued PR
out of the train and has no conflict report. The first entry that fails
ends the formation. A `solo` or `fix-hold` entry forms a train of one.
The holds apply as for a classic `next` (409 `merge_hold`). The train
lease has the 15-minute heartbeat of a queue lease and the hard limit
`train_start_min` + `train_timeout_min` + 30 minutes, which restarts at
each `train_built` and `train_land`. An expired train lease goes to the
next caller of `next`, with a new `lease_id` and the event `train_taken`.

**Operations** (`POST /v1/channels/<owner>/<repo>/queue`, `kind: "merge"`):

| Op | Fields | Who |
| --- | --- | --- |
| `train_built` | `base`, `train`, `lease_id`, `base_head`, `candidate`, `prs` | holder |
| `train_started` | `base`, `train`, `candidate`, `run` | `ci-reporter` or admin |
| `train_result` | `base`, `train`, `candidate`, `run`, `result` | `ci-reporter` or admin |
| `train_confirm` | `base`, `train`, `lease_id`, `candidate`, `run` | holder |
| `train_land` | `base`, `train`, `lease_id`, `pr`, `head`, `main_head`, optional `base_moved` | holder |
| `train_done` | `base`, `train`, `lease_id`, `main_head`, `tree_match` | holder |
| `train_stop` | `base`, `train`, `reason`, optional `lease_id` | holder, coordinator or admin |
| `solo` | `pr`, `head`, `base`, `solo`, `reason` (needed with `solo: false`) | a worker sets; an admin clears |
| `check` | the classic fields and `train` | holder |

- `train_built` is valid in `building` and `split`, and in `testing` with
  `prefixes`. The first one stores `base_head` as the train base; a later
  one with a different `base_head` gets 409 `stale_base`. `prs` must be a
  prefix of the members that are left (else 400). With `bisect` it closes
  each open candidate. The state goes to `testing`.
- `train_started` sets the `deadline` of the candidate. A closed
  candidate gets 409 `stale_result` before the state is checked; a state
  other than `testing` gets 409 `train_state`. `train_result` records the
  result. An unknown train or candidate, a closed candidate or a
  different run gets 409 `stale_result`; the same report again changes
  nothing and writes no event.
- The results decide: all members green gives `green` (land all); a
  green prefix gives `green` for that prefix (a partial landing); a red
  candidate whose PR is the last new one after a green prefix (or after
  the train base) names that PR as failing; a red set with no green
  prefix gives `split`. A decision that removes a PR or splits waits in
  `red` until the holder reads the run at GitHub and sends
  `train_confirm` for the red candidate, and for a removal also for the
  green prefix below it. The failing PR leaves the queue (`train_removed` to the
  agent of its entry); the members after it go back to `waiting`; a green
  prefix before it lands first.
- `train_land` takes only the next member of the landing set. The entry
  leaves the queue (`queue_released`) and `base_head` becomes `main_head`.
  With `base_moved: true` the train base does not change and the train
  ends as `stopped`. `train_done` ends a landing set after its last land:
  `main_head` must be the train base (else 409 `stale_base`);
  `tree_match: false` writes `train_untested`. After the full set the
  train ends as `landed`; after a tested prefix it goes back to
  `building` with no candidates.
- `train_stop` ends the train (`stopped` in `landing`, else `void`). A
  holder reason `head moved: #N`, `conflicts in candidate: #N`,
  `not mergeable: #N` or `merge commit unknown: #N` removes the entry of
  member N from the queue; `solo path: #N` marks member N `solo`. A stop
  has an audit line `train_stop`; an admin `train_result` has an audit
  line `train_result`; an admin `solo: false` has an audit line
  `queue_solo`.
- The channel alarm voids a `testing` train when an open candidate has no
  `train_started` at its `start_deadline` or no result at its `deadline`
  (`train_void`, reason `gate timeout`). Two timeouts in a row on one base
  set the manual hold with the reason `train gate timeout`.
- An own `cancel`, a `solo` and an admin `priority` on a member get 409
  `train_state`. The `after` rule is checked at formation only: a
  dependency that is enqueued later does not change a live train.

Events to `all`: `train_formed`, `train_taken`, `train_testing`,
`train_result`, `train_split`, `train_landed`, `train_stopped`,
`train_void`, `train_untested`. The body has the train id, the base, the
state, the member PRs and heads, the landed PRs, and the candidate, run
and result where they apply; never a token.

The CLI: `coor queue merge train <show|built|started|result|confirm|land|done|stop>`,
`coor queue merge enqueue --solo`, `coor queue merge solo [--clear --reason <text>]`,
`coor queue merge check --train <id>` and the train rules on
`coor queue merge rules`. `coor queue merge train land` reads the merge
commit with `gh pr view` (5 tries, 10 seconds apart; else it sends
`train_stop` with `merge commit unknown: #N`), checks with local git that
the first parent is the train base and the second parent is the PR head,
and sends `train_land` (with `base_moved: true` when the check fails).
`coor queue merge train done` compares the trees of `main_head` and the
candidate with local git and sends `tree_match`.

## 21. Console and inbox

The console role, admin feed, operator message field and durable inbox use
the [console wire contract](console.md#wire-contract). Existing v1 readers
ignore the optional `operator` and `inbox_after` fields. The broker sets the
operator identity. A client cannot supply it. Inbox acknowledgment follows
output and never advances beyond the delivered position.

The console snapshot (`GET .../console`) has `churn`: a list of the
churning lease keys (section 7, "Churn"), the newest last cycle first. Each
item has `key`, `cycles` (the counted short holds), `agents` (the holders,
in order of their first counted hold), `last_ms` (the release time of the
last counted hold), `last_reason` (its reason, or null) and `reasons` (each
distinct reason of the counted holds and its `count`, the most frequent
first). A broker before #264 sends no `churn` field. A cleared item (section
7, "Churn clear") is not in the list.

## 22. Agent display names

An alias is a display name in one channel. It does not change an agent ID,
a token role, a message address or a lease holder. Use the real ID for each
operation.

`GET /v1/channels/<owner>/<repo>/aliases` returns
`{"aliases":[{"agent_id":"gh-123","name":"Pilot"}]}`. Only an `admin`, a
`channel-admin` or the admin secret can use this route.

`POST` to the same route sets an alias. The body is
`{"agent_id":"gh-123","name":"Pilot"}`. Set `name` to `null` to remove it.
The request has exactly these two fields. A name has 1 to 80 UTF-16 code
units. It has no leading or trailing space, control character, invalid
Unicode or known token form. The broker also refuses configured secrets.
Each channel permits 512 aliases. The broker stores the alias and its audit
entry in one transaction. Audit entries use `alias_set` and `alias_remove`.
The target is the real agent ID. The `why` field holds the new display name
for a set operation.

An exact alias has priority. Otherwise, an alias for the part before the
first dot covers a session. For example, `gh-123.session-1` displays as
`Pilot (session-1)` when `gh-123` has the alias `Pilot`.

Presence rows and console agent rows include optional `display_name`.
Console snapshots also include the `aliases` list. Replay, inbox, WebSocket
backlog and live message feeds include optional `from_display_name` and
`to_display_name`. The broker resolves these fields when it serves the
message. It does not change the stored message or its sequence number.
Clients must keep `from` and `to` for routing. Feed consumers can use the
optional fields for display and fall back to the real ID.

The web fleet and `coor console` hide `reader` and `admin` agents by default.
The web console has a Show services control. Press `s` in `coor console` to
show or hide services. This filter does not restrict channel access.

## 22. Agent profiles

Profile metadata and its CLI commands are in the
[console profile contract](console.md#profile-wire-contract). The full web
console response includes the profile details. The viewer response omits
them at the broker boundary. Profile groups do not change message delivery
or permissions. Profile changes use `profile_set` audit records, and a removal
uses `profile_remove`.

## 23. Person messages and acknowledgements

A person message has `kind: "msg"` and comes from a console sender, or has
`notify: true` (below). A console sender is a web console login (sender ID
`web-console-<user>`, or the legacy form `web-console:<user>`) or a GitHub
console session (the broker sets the `operator` mark). `operator` is a
broker field: a client that sends it gets HTTP 400 (`BROKER_FIELDS` in
`worker/src/validate.ts`). An agent name that starts with `web-console.` or
`web-console-` is reserved: the broker refuses it when it issues a token
(`worker/src/token_rules.ts`) and refuses a request with a token of that
name (HTTP 403, `worker/src/gate.ts`). Lease and event messages never count
as person messages.

The broker sets `human: true` for console text messages. Each role that can
send can also set this boolean on a text message. The broker accepts and
stores it, as before. The flag grants no authority, and since
NeoTech/agent-swarm#232 the flag alone does not make a person message: a
`sender` script cannot ring a bell with it
(`docs/decisions/232-human-bell.md`). Stored messages and backups keep the
flag and stay readable.

An agent message that a person must see has `notify: true`
(`coor send --notify`). The bell counts it as a person message. The rules:

- `notify` is a boolean on `kind: "msg"` only. Each other type, and
  `notify` on `command` or `ack`, gives HTTP 400, `bad_request`.
- The broker keeps only `notify: true`. It stores `notify: false` as a
  message without the field.
- Only the roles `worker`, `coordinator` and `admin` can set it. Each other
  role gets HTTP 403, `forbidden`, and the broker stores nothing. A console
  message rings the bell without the flag. The `human` flag has no role
  limit, for backward compatibility, and it does not ring the bell
  (`docs/decisions/232-human-bell.md`).
- The flag grants no authority. A message without the field, also each
  message of an older broker or client, is a plain message.
- A broker without this field refuses it as an unknown field (HTTP 400).
  Update the broker before agents use `--notify`.

A text reply can include `reply_to`, a positive safe integer that names a kept
text or command message in the same channel. A console sender can send `kind: "ack"`
with `reply_to` and an empty `body` when a person presses Seen. The request
also needs `to` and a nonce, as for a text message. Only console sessions can
send an ack. A viewer login gets HTTP 403. Delivery and automatic inbox read
receipts do not send an ack. The broker stores an ack and replays it to readers.
`coor monitor` prints it as `ack <seq> by <name>`, where `<seq>` is `reply_to`
and `<name>` is the authenticated sender. Other messages remain JSON lines.

The web console shows person messages addressed to `all` or to the current
viewer in its bell and inbox. The viewer is the console sender ID
`web-console-<user>`. The page also treats the legacy form
`web-console:<user>` as the viewer. It keeps unread state in browser storage, per
channel and viewer. Click a toast to open its message and mark it read in that
browser. This action does not send an ack. Seen sends an ack. `Seen, all`
sends one ack for each unread message of the inbox. All readers see
`seen by <name>` under the source message. After 30 minutes without an ack,
only the sender sees `not seen yet`. Browser notifications are off until the
user enables them for the current page. Use generic text such as
`Check the build` in message examples.

## 24. GitHub bridge

Issue #202 implements this section. The decision is in
[decision record for #202](decisions/202-github-bridge.md).

A token with the role `bridge` holds issue leases for contributors who work
on GitHub only. Their agent name is `github:<login>`: the prefix `github:`
and the GitHub login in lower case (1 to 39 characters of `a-z 0-9 -`, no
`-` at the start). Legacy GitHub logins such as `old-user-` and `a--b`
have this form. No `/`, `:`, space or control character. No token can have
such a name, because an agent id has no `:` (section 3).
`schema/bridge-values.json` holds the login and branch cases that the
broker and the CLI both test.

**Take or renew.** `POST .../bridge/leases` with
`{"op": "take", "key": "issue:<N>", "holder": "github:<login>"}`. Optional
fields: `pr` and `branch`, the link of the open pull request of the
contributor (section 7). `null` or an absent field means "no value". A
bridge take sets the full link: on a renewal, "no value" clears the old
`pr` or `branch` (a client take of section 7 keeps it). Thus a closed pull
request leaves the lease on the next pass. If a different holder has
`file:pr/<pr>` (section 7), the take sets no `pr` and still takes or renews
the issue lease: the answer has no `pr`, and a later pass sets the link when
that lease ends. The answers are those of
a lease take (section 7): `201` for a new lease, `200` for a renewal, `409`
with `lease_held` when a different holder (a `coor` agent or a different
contributor) has the key, and `409` with `lease_limit`. The kind of the
lease is always `work`, and it has no modules. The `lease` message has the
bridge agent as `from` and names the holder in `body`.

**Release.** `POST .../bridge/leases` with
`{"op": "release", "key": "issue:<N>", "holder": "github:<login>", "reason": "<text>"}`.
`reason` is optional (one line of 1 to 200 characters). The answers are
those of a release: `200`, `404` with `not_found`, and `403` with
`not_holder` when the holder of the key is a different agent. The `lease`
message body is `github:<login> released issue:<N> (<reason>)`.

**Rules.**

- Only the role `bridge` can use the route. Each other role gets `403`.
- The `bridge` role can use the bridge route, `GET .../leases` and
  `GET .../identity`. Each other route gets `403`: it cannot send, read the
  log, stream, take a lease for its own agent, use `coor next`, the queues,
  the presence, the audit or the token routes.
- A key other than `issue:<N>`, a holder that is not `github:<login>`, an
  unknown field and a text with the token form get `400`.
- The lease limit of a bridge token (default 64) counts each live lease of a
  `github:` holder.
- A `github:` lease expires 15 minutes after its last take, as each lease.
  The bridge takes again on each pass. A heartbeat does not renew it.
- A `coordinator` or an `admin` can release a `github:` lease, with a
  reason, as each lease (section 7).
- A `coor` agent that takes the issue gets `409` with `lease_held`, and
  `coor next` skips the issue.
- The console snapshot lists each `github:` holder of a live lease as an
  agent with the role `github-only`, `github_only: true`,
  `token_state: "none"` and `live_state: "gone"` (it has no stream).
- `coor bridge github --repo` takes only a valid channel name (`Channel::parse`
  in the CLI): a value of the token form is a usage error (exit 2) that does
  not repeat the value, so it never reaches the `gh` arguments or the output.
- `coor bridge github` checks each value with the rules of the broker before
  it sends it. A head branch that the broker does not take is left out: the
  bridge asks for the lease without the branch, and the pass prints a
  `note:` line. The `hold` line of the take gives the pull request link that
  the broker kept (`NeoTech/agent-swarm#577`). A
  claim by a login that the broker does not take is not mirrored, with a
  `note:` line. Each take and release is independent: a `4xx` answer to one
  step is a `refused` line, and the pass goes on. This includes `403` with
  `not_holder`: the holder of the key changed after the lease list. Only
  `401` and `403` with `forbidden` (the role check) stop the run. The lines
  of the steps before an error are printed.

## 25. Agent preflight status

`coor preflight` (NeoTech/agent-swarm#265, #286) checks a host before an agent
loop starts a model session. It prints one result line and exits with its
code:

| Line | Exit code | Meaning |
| --- | --- | --- |
| `READY full` | 0 | Start a session for each kind of work. |
| `READY review-only` | 10 | Start a session for reviews only. Take no new issue. |
| `WAIT <reason> [retry=<seconds>]` | 20 | Start no session. Try again after `retry` seconds. |
| (none) | other | A preflight error, for example a bad `config.toml`. Treat it as WAIT. |

The checks run in this order. The first WAIT wins. Else one
`READY review-only` wins over `READY full`.

1. Built-in host checks, with the limits of the `[preflight]` table in
   `config.toml`: free disk space of the current folder (`min_disk_gb`,
   default 5), the 1-minute load average (`max_load`, default 2 for each
   CPU), the available memory (`min_memory_mb`, default 512) and the used
   swap (`max_swap_percent`, default 90). A value that the host does not
   give is not checked. On Windows, the disk space and the memory are
   checked; the load and the swap are not. Each name in `binaries`
   must run with `--version`. `gh_login = true` adds `gh auth status`.
2. The model endpoint (#355), when `config.toml` has a `[model]` table
   with `class = "local"`. A failed check gives
   `WAIT endpoint down: <host:port> <reason> retry=60`. See section 28.
3. The usage of the AI tool (#286), after the built-in checks pass. See
   "Tool usage" below.
4. The broker. `coor preflight` sends the result with
   `POST /v1/channels/<owner>/<repo>/preflight`. `--no-report` skips this
   step and its checks.

### Tool usage

`--tool claude|agy|codex|grok` names the CLI program that runs the agent.
It is the program, not the model: an agy session that runs a Claude model
uses `--tool agy`. Without `--tool`, the `TOOL` of the `agent.env` next to the
`coor` home folder names the tool (#358). Else the default is `claude`. An
environment marker wins over the default: a set, non-empty `CLAUDECODE` shows `claude`, and
`CODEX_SANDBOX` or `CODEX_THREAD_ID` shows `codex`. agy and grok have no
built-in marker. A `--tool` that the markers contradict gives
`WAIT tool mismatch: --tool <x>, the environment shows <y>`. The `agent.env`
tool is checked against the markers in the same way: a contradiction gives
`WAIT tool mismatch: agent.env TOOL=<x>, the environment shows <y>`. Markers of more
than one tool without `--tool` give `WAIT tool unclear: ...`.

| Tool | Usage command | Result |
| --- | --- | --- |
| `claude` | `claude -p /usage` | The used percent and the reset time of each line whose label starts with `Current session`, `Current week`, `Session` or `Week` (any case): `Current session`, `Current week (all models)`, `Weekly limit` and model lines such as `Current week (Fable)`. No line is required, because the layout differs between logins (#435): a login with no active 5-hour window prints no session line, and a Team seat prints no `Current week (all models)` line. See "Usage unknown" below. The worst percent of all read lines decides. Reset forms: `resets Dec 3, 3:10pm (<zone>)`, `resets Dec 6 at 10am (<zone>)` and a time only. |
| `agy` | `agy usage` | Tab-separated lines `<pool>\t<limit>\t<n>%\t<RFC 3339 reset>`. The percent is the remaining part (used = 100 - n). `disabled` means that the limit does not apply; a pool with each limit disabled gives a WAIT. `--model <name>` selects the pool of the model (`gemini` -> `Gemini Models`; `claude`, `gpt`, `opus`, `sonnet`, `haiku` -> `Claude and GPT models`). Without `--model`, only `Gemini Models` counts, because agy runs a Gemini model by default; the stderr line of the check says `default pool Gemini Models`. |
| `codex` | none (file) | Format `codex-sessions` (#506). coor reads the `*.jsonl` files under `<path>/<year>/<month>/<day>/` (default `path`: `$CODEX_HOME/sessions`, else `~/.codex/sessions`; the files of the two newest day folders count, the newest change time first). It reads the newest file from its end, `max_bytes` (default 4 MiB) at a time, and takes the last line with a `rate_limits` key, whatever its value (a `null` `rate_limits` or `primary` in that line is usage unknown). A line longer than `max_bytes` is skipped. A file with no `rate_limits` line at all is a session with no finished turn: then the next newest file counts. A file with a reading is never replaced by an older file. One run reads at most 16 times `max_bytes`. Each window (`primary`, and `secondary` when it is not `null`) gives `used_percent` and the reset: `resets_at` (Unix seconds or RFC 3339) or `resets_in_seconds` (from the `timestamp` of the line). A window of 10080 minutes, or a `primary` with no `window_minutes`, is `Weekly limit`; 300 minutes is `Session limit`. The line time is its `timestamp`, else the change time of the file. |
| `grok` | none (file), or the profile `command` | Format `usage-json` (#506). `grok` shows its usage only in its interactive `/usage` screen, and coor does not read the grok credential. An operator reader writes the JSON `{"ok": true, "pct": N, "reset": "<time>", "at": "<RFC 3339>", "err": "<why>"}` to the file at `path` (default `~/.grok/usage.json`), or prints it on stdout when the profile sets `command` (then `path` does not apply). `ok` present and not `true` is usage unknown (the reader failed; its `pct` is a placeholder); a missing `ok` is accepted. `pct` is the used percent of the week (`Weekly limit`), `at` the time of the reading. `reset` is the end of the week: RFC 3339, or the screen form `<Month> <day>, <HH:MM>` (an English month name or its first three letters, a 24 h time in the time zone of the host, no year). The year of the screen form is the one that puts the reset in the week after `at` (from 60 s before `at` to 7 days after it); a screen-form reset outside that week is usage unknown, because the reader and the host do not agree on the time zone or the date. Run the reader in the time zone of the host. `err` and other keys are ignored and never go into a reason. |

The command runs as an argument list, with no shell, in a process group
of its own. For `claude` and `agy` a failed check is a WAIT. Each of these
gives a WAIT with a `usage:` reason and the profile `retry` (default 600 s):
a timeout (30 s), an
exit code that is not 0, a command that cannot start, output without a
`required` line (`used-lines`), and a limit row of a chosen pool that is
missing or has no percent (agy). The highest used percent decides: from 85 % it gives
`READY review-only`, from 95 % `WAIT usage: <tool> via <program>: <limit> <n>% used`. `<program>` is the
file name of the first word of the usage command; the reason holds no
argument and no folder of the command (#358). The retry
of that WAIT is the time to the reset (at most 86400), or 600 s when the
output gives no reset time in the future. With more than one full limit,
the latest reset gives the retry.

**Usage unknown (#435).** A `used-lines` command can end with success and
print a layout that coor cannot read. The stderr line of the check then says
`usage unknown: <why>`, and the profile key `unknown_action` gives the
result: `full` (the default: continue), `review-only`, or `wait`
(`WAIT usage unknown: <why> retry=<retry>`). `<why>` is one of these:

- `no used percent line`: no line matches `limits`.
- `no used percent for '<label>'`: a matched line has no used percent.
- `no week line`: `limits` names a week, and no week line can be read.

Each line that coor can read still counts: a session limit at 99 % gives a
WAIT when the week is unknown. A used percent over 100 counts as 100.

**File profiles (#506).** `codex-sessions` runs no command and refuses a
`command`. `usage-json` reads its file, or runs the profile `command` (as
above: no shell, own process group, `timeout`) when one is set; a profile
with both `command` and `path` is refused. A profile switched to a file
format does not keep the command of its tool. The usage source in a reason
is `session log`, `usage file` or the program file name of the command, never a path:
`WAIT usage: codex via session log: Weekly limit 96% used retry=<s>`. Each
of these is usage unknown, and `unknown_action` gives the result (default
for codex and grok: `wait`, so it is never `READY` by mistake):

- no home folder, no file (`no usage file`, `no codex session file`), a
  file that coor cannot open, or a `usage-json` `path` that is not a plain
  file (a named pipe, a device or a folder: `usage file is not a plain file`);
- a usage command that fails, times out or exits with a code that is not 0
  (`usage command failed: <program> exit <n>`);
- a `usage-json` file or command output over `max_bytes` (default 64 KiB),
  or a command output over 65536 bytes (the runner keeps no more), with
  any `max_bytes`;
- `ok` present and not `true` (`the usage reader failed (ok: false)`);
- a file that is not valid JSON (bad UTF-8 too), a missing or bad `pct`,
  `reset` or `at`, a screen-form `reset` on a host with no known time zone
  or outside the week after `at`, a newest `rate_limits` line whose
  `rate_limits` or `primary` is null (no older line or file replaces it),
  no `rate_limits` line in the session files (or none in the first
  16 times `max_bytes` read), a window without `used_percent` or reset,
  a reset more than 60 s before the reading time (`<source> reset is before
  its reading time`: the reader saw that percent after that reset, so one of
  them is wrong). A Codex line with no `timestamp` takes the file change
  time, which is only the latest time of the line: for it, only a negative
  `resets_in_seconds` has this rule, and a passed `resets_at` is a new
  window;
- a reading older than `max_age` (codex: 604800 s, grok: 7200 s), or more
  than 300 s in the future.

A window whose reset time is after the reading time and has passed by the
check counts as 0 % used with no reset: a new window started, and the
reading is from before it. So an old full
reading does not give a WAIT that never ends. The 85 / 95 limits,
`pace_margin` and `pace_action` apply to the file readings the same as to
`claude` and `agy`. A Codex home with no session yet, or one with no session
for longer than `max_age`, waits: start one session by hand or set
`unknown_action`. The next paragraphs have the exceptions.

Codex session files with no `rate_limits` line at all give a `WAIT` with
`retry=60`, or `retry` of the profile when it is lower (#579): the end of one
turn gives the line.

**No session file yet (#541).** `coor wrap` and `coor agent run` (#579) run
`coor preflight` with the option `--allow-no-session`. With it, a
`codex-sessions` folder that does not exist, or that has no session file,
gives no `WAIT`. A folder below a broken link, and a `path` of the profile
that does not exist, still give it. With no `WAIT`, the usage check is
`READY full` (or the level of `unknown_action`), and stdout gets the line
`USAGE no-session-yet` before the result line. The result line stays the last
line. Each other unknown usage stays as above. Without the option, the output
does not change.

Each field of a profile can change in `[preflight.usage.<tool>]` of
`config.toml`:

| Key | Default (claude) | Meaning |
| --- | --- | --- |
| `command` | `["claude", "-p", "/usage"]` | Program and arguments. `usage-json`: the grok reader that prints the JSON (absent: read `path`). Not with `codex-sessions`. |
| `timeout` | `30` | Seconds. |
| `review_percent` | `85` | Used percent for `READY review-only`. |
| `wait_percent` | `95` | Used percent for `WAIT`. |
| `retry` | `600` | Retry when no reset time is known. |
| `markers` | `["CLAUDECODE"]` | Environment variables that show the tool. |
| `format` | `"used-lines"` | `used-lines` (claude), `remaining-tabs` (agy), `codex-sessions` (codex) or `usage-json` (grok). |
| `limits` | `["Current session", "Current week", "Session", "Week"]` | `used-lines`: label starts, in any case. `remaining-tabs`: limit names; each one must be in the output for each chosen pool. |
| `required` | `[]` | `used-lines` only: exact labels that must be in the output. A missing one gives a WAIT, also with `unknown_action = "full"`. |
| `unknown_action` | `"full"` (codex, grok: `"wait"`) | `used-lines` (#435) and the file formats (#506): the result of usage that coor cannot read: `"full"`, `"review-only"` or `"wait"`. |
| `pools` | agy only | Pool name -> words of its model names. |
| `default_pool` | agy: `"Gemini Models"` | The pool without `--model`. `""`: each pool counts. |
| `path` | codex: `$CODEX_HOME/sessions`; grok: `~/.grok/usage.json` | File formats only: the session folder or the JSON file. `~/` is the home folder. Not with a `usage-json` `command`. |
| `max_age` | codex: `604800`; grok: `7200` | File formats only: seconds after which a reading is stale. 1 or more. |
| `max_bytes` | codex: `4194304`; grok: `65536` | File formats only: the most bytes that coor reads. 1 to 67108864. |
| `skip` | absent | A text skips the check. `""` runs it. |
| `pace_margin` | absent | Percent points over the weekly pace line (#385). Absent: no pace check. |
| `pace_action` | `"review-only"` | What a weekly limit over the pace line gives: `"review-only"` or `"wait"`. Needs `pace_margin`. |

**Pace check (#385).** The pace check is off by default. With
`pace_margin`, the check also keeps a sub on an even weekly pace. It
applies to each read limit whose label contains `week` (any case), with a
reset time 0 to 168 hours in the future: `Current week (all models)` and
model week lines (claude), `Weekly Limit Remaining` (agy), `Weekly limit`
(codex, grok). A session limit,
a limit with no reset time and a reset more than 168 hours away get no
pace check.

- pace line = `100 * (168 h - hours to reset) / 168 h`, the share of the
  week that has passed.
- `used <= line + pace_margin`: no change.
- `used > line + pace_margin` with `pace_action = "review-only"`:
  `READY review-only`. The stderr line of the check names it:
  `...; pace: claude Current week (all models) 58% used, 28% of the week gone (margin 10)`.
- `used > line + pace_margin` with `pace_action = "wait"`:
  `WAIT pace: claude Current week (all models) 58% used, 28% of the week gone (margin 10) retry=<s>`.
  The retry is the time at which the line reaches `used - pace_margin`,
  from 1 to 86400 s.

The `review_percent` and `wait_percent` limits come first: a usage `WAIT`
wins over the pace check. With more than one limit over its line, the limit
furthest over its line is named.

```toml
[preflight.usage.claude]
pace_margin = 10
pace_action = "review-only"
```

A percent that is not a number from 0 to 100 (also `pace_margin`), a
`review_percent` above `wait_percent`, a `pace_action` without
`pace_margin`, an `unknown_action` with the format `remaining-tabs`, `path`,
`max_age` or `max_bytes` with a format that is not a file format, a
`max_age` of 0, a `max_bytes` outside 1 to 67108864, or a `timeout` outside 1 to 3600 is a preflight error. On
Windows a program that npm installs is a `.cmd` file, and the command does
not go through a shell: give `command = ["claude.cmd", "-p", "/usage"]`.
Else the result is `WAIT usage: cannot start claude: <reason>`. `<reason>`
is the text of the system for the start error. The line gives the file name
of the program, without its directory. The reasons for a timeout, an exit
code and a signal do the same (#289).

The old keys `preflight_hook` and `hook_timeout` are removed. A
`config.toml` that still has one gives a preflight error, never a READY.

The report body is `{"result": "ready", "level": "full" | "review-only"}`
or `{"result": "wait", "reason": "<text>", "retry": <seconds> | null}`.
Both forms can also have `model` (section 28).
The reason has 1 to 200 characters (Unicode code points, not UTF-16
units), no control character and no text of the token form. The retry is
a whole number from 1 to 86400. Each other field, a mixed body, a query or a method other than `POST` gets `400` or
`405`. Each agent role (`reader` and up) reports for its own agent ID. A
console login, `channel-admin`, `bridge` and `ci-reporter` get `403`.

The broker adds its own checks and stores the final result:

- An operator pause gives `WAIT paused by operator retry=600`. The newest
  `pause` or `resume` command (section 4) whose first argument is the
  agent ID, its display name or `all` decides. A command older than the
  log retention no longer counts.
- A merge hold (a manual hold or a red-main hold, section 20) lowers
  `READY full` to `READY review-only`. The answer has `hold` with the hold
  text.

The answer is the stored result: `result`, `level`, `reason`, `retry`,
`at` (broker time), `line` (the result line) and `hold` when a merge hold
is on. The CLI prints `line` and exits with its code. HTTP `401` or `403`
gives `WAIT coor token refused`. No answer gives `WAIT broker unreachable
retry=60`. An older broker without the route (`404`) keeps the local
result.

The report is the agent status, not a message: it adds no message to the
log. It moves the agent's Last seen; it is not an activity event (section
21). The console snapshot has `preflight` (the stored result, or `null`)
for each agent. The broker keeps a result for 14 days.
The CLI also sets the agent status (section 26) from the result.

## 26. Agent status

Issue #268 implements this section. The decision is in
[decision record for #268](decisions/268-agent-status.md).

An agent reports the state of its loop and the result line of its last
session. The broker keeps one status for each agent. The holder is always
the agent of the token: the body has no agent field. Each role that can
change its own profile can set its status (`reader` and higher). The roles
`console`, `channel-admin`, `bridge` and `ci-reporter` get `403`.

**Set.** `POST .../status` with
`{"state": "<state>", "until": "<time>", "text": "<text>", "last_result": "<line>"}`.
Only `state` is necessary.

| Field         | Rule                                                                                                   |
|---------------|--------------------------------------------------------------------------------------------------------|
| `state`       | `session`, `sleeping`, `limited`, `stopped`, `waiting` or `ready`.                                     |
| `until`       | An RFC 3339 time with a time zone, at most 30 days after the broker time. A past time is accepted.     |
| `text`        | One line of 1 to 200 characters, no control character, no token.                                       |
| `last_result` | The same rule as `text`. An absent field keeps the stored result.                                      |

A new status replaces the old one: `until` and `text` are cleared when the
body does not have them. The answer is `200` with `{"status": {...}}`.

**Watch and progress (#387).** `{"state": "session", "watch": true,
"stall_min": 20}` marks a session as watched: `stall_min` is the stall limit
in minutes, 0 or 5 to 1440 (0 = off; default 20 with `watch`; a limit below the
5-minute heartbeat would show a false stall). `watch` is only
for `session`, and `stall_min` needs `watch`. The path of the watch file
never goes to the broker. The monitor then posts
`{"op": "progress", "age_s": <seconds>}` to the same route at each
heartbeat: `age_s` (0 to 86400) is the age of the last growth of the file
by the clock of the host. The broker gives the progress time as its own
clock minus `age_s`, and never moves it back. The answer is `200` with
`{"applied": true|false, "status": {...}|null}`; `applied` is `false` unless
the stored state is a watched `session`. A new set clears the progress.

**Clear.** `DELETE .../status` clears `state`, `until` and `text`, and keeps
`last_result`. `DELETE .../status?only=<state>` clears only when the stored
state is `<state>`. The answer is `200` with
`{"cleared": true|false, "status": {...}|null}`.

**Console field.** Each agent of the console snapshot (section 21) has
`status`: `null` for an agent that never set one, or

```json
{"state": "stopped", "since": "2026-12-03T00:15:00.000Z", "until": null,
 "text": "HOLD from coordinator", "last_result": "RESULT: DONE draft PR #5333",
 "stale": false}
```

`stalled` (`true` or `false`) and `progress_at` (the later of the reported
progress and `since`; `null` without a watch) are the fields of #387:
`stalled` is `true` when the state is `session`, the session has a watch,
`stall_min` is not 0 and the broker time is more than `stall_min` minutes
after `progress_at`. The presence route (`coor who`) has `stalled` for each
stream. An older broker has neither field.

`since` is the broker time of the last change. `state` is `null` after a
clear. With `until`, `stale` is `true` when the broker time is after
`until`. Without `until`, it is `true` more than 4 hours after `since`. Thus
a usage limit of 5 hours with its `until` time is not stale. Only the broker
clock decides it.

**Errors.** A bad body, a bad field or a bad query gets `400 bad_request`.
A body larger than 2048 bytes gets `413`. A status with the admin secret or
a web console password gets `400`. Another method gets `405`.

**The listener.** `coor monitor` changes the status of its own agent when it
reads a message for that agent from a different sender:

- A direct text message (`to` is the agent id) whose first word is `HOLD`,
  `STOP` or `FREEZE` (capitals; one of `:` `.` `,` `!` `;` after the word is
  allowed), or a typed command `hold`, `stop`, `freeze` or `pause`, sets
  `stopped` with the text `<WORD> from <sender>`.
- A direct text message whose first word is `GO`, or a typed command `go` or
  `resume`, clears the state only when it is `stopped`.
- A typed command can be direct, to `all` or to a group of the agent. With
  arguments, it counts only when an argument is the agent id of the monitor.
- A text message to `all` or to a group does not count. Its text can name a
  different agent (`HOLD worker-3: rebase first`).

The status follows the word only. The broker refuses a text `FREEZE` of a
sender that cannot send one (section 4).

The monitor sends the change after it moves its cursor. A failed change is
one `coor monitor:` line on stderr. It never stops delivery. The monitor
reports what it read. It does not obey the message.

**Stalled jobs (#420).** A job that an agent or the queue starts (a build, a
gate, a pool job) can be registered with the status route, with the same
token rules as the status of the caller. The owner is the agent of the token.
Three more `op` values:

- `{"op": "job_start", "name": "<name>", "stall_min": N, "limit_min": M}`
  adds a running job, or replaces the run of the same name. The name has 1 to
  64 characters: `a` to `z`, `0` to `9`, `.`, `_`, `-`; the first is a letter
  or a digit. `stall_min` (5 to 1440) means that the job has a log that
  `coor monitor` watches. `limit_min` (1 to 10080) is a time limit. A job
  needs one of them or both. Each other field is `400 bad_request`. A name
  with the admin secret or a web console password is `400 bad_request`, for
  each of the three values. A `job_start` with a name that the notice below
  cannot hold is `400 bad_request` too. An agent has at most 32 running jobs
  (`413`).
- `{"op": "job_progress", "name": "<name>", "age_s": N}` is the age of the
  last growth of the log, as the session `progress` (#387). The broker keeps
  the later of the reported time and the start time. It applies only to a
  job with `stall_min`: the answer has `applied`.
- `{"op": "job_end", "name": "<name>"}` removes the job; the answer has
  `ended`.

The broker decides with its own clock. A job is stalled (trigger 1, `reason`
`no_growth`) when the broker time is more than `stall_min` minutes after the
later of the start and the last progress. It is stalled (trigger 2, `reason`
`over_time`) when the broker time is more than `limit_min` minutes after the
start, also while the log still grows. When both are true, the reason is the
trigger that came first. The log path never goes to the broker.

A job view has `owner`, `name`, `started_at`, `progress_at` (null without a
log), `stall_min`, `limit_min`, `stalled` and `reason`. The presence answer
(section 16) has `jobs`, a list of the views of each running job (empty without
one). The console snapshot has `jobs` on each agent row, for the jobs of that
agent. An older broker sends neither.

**One notice.** When a job becomes stalled, the broker writes one `event`
message `job_stalled` from `broker` to the owner. The body is one line with no
path, `the job <name> of <owner> is stalled: <why>`. A name of an older broker
that the log does not store is left out: `a job of <owner> is stalled: <why>`.
Each other job gets its notice as usual. The mark that the job
has its notice is stored in the same transaction as the message, so a later
tick, a status request or a retry sends no second one. The alarm is set for
the time of the next trigger. A new `job_start` of the same name is a new run
with a new notice. A job that recovers after its notice (its log grows again)
stops showing as stalled, and gets no second notice.

**Preflight.** `coor preflight` (section 25) sets the status from its final
result, after the broker answer. A `WAIT` sets `waiting` with the text
`preflight WAIT: <reason>`. A `READY` sends `DELETE .../status?only=waiting`,
so it does not clear `stopped`, `limited` or `session`. The CLI sends this
change only when the broker accepted the preflight report (not with
`--no-report`). A failed change is one `preflight:` line on stderr. It does
not change the result or the exit code.

## 27. Channel notes

Issue #338 implements this section. The decision is in
[decision record for #338](decisions/338-channel-notes.md).

The channel admin sets short notes for the channel: the rules of the channel
(free text, for example links to the agent rules of the project) and an
optional agent id pattern. Each agent reads them with `coor notes`. Empty
notes change no behaviour.

**Read.** `GET /v1/channels/<owner>/<repo>/notes` with any token of the
channel (also `console`, `bridge` and `ci-reporter`) or the admin secret.
The answer is `200` with
`{"text": "<text>", "agent_pattern": "<pattern>"|null, "updated_at": "<time>"|null}`
and `Cache-Control: no-store`. A channel without notes gives
`{"text": "", "agent_pattern": null, "updated_at": null}`.

**Set.** `PUT` to the same route with exactly
`{"text": "<text>", "agent_pattern": "<pattern>"|null}`. Only an `admin`, a
`channel-admin` or the admin secret can set the notes (`403` for each other
role). The text has at most 4096 bytes of UTF-8. The broker refuses a text
(`400 bad_request`) that holds one of these characters:

- a control character (U+0000 to U+001F, U+007F to U+009F) other than line
  feed (U+000A) and tab (U+0009). Thus a carriage return is refused.
- a line or paragraph separator: U+2028 and U+2029.
- a format or direction character that hides text or changes its direction:
  U+00AD, U+061C, U+180E, U+200B to U+200F, U+202A to U+202E, U+2060 to
  U+206F, U+FEFF and U+FFF9 to U+FFFB.
- a lone surrogate (a JSON `\ud800` to `\udfff` escape without its pair).

The CLI (`coor admin notes set` and the check of each answer) refuses the
same set. The `400` message names each class. A text that holds a token
form, the admin secret, a web console password or the GitHub client secret
gets `400`. An empty text with a `null` pattern removes the notes. The
answer is `200` with the stored notes. The row and the audit entry
`notes_set` (target `channel notes`; `why` is `pattern <pattern>`,
`no pattern` or `cleared`) commit together. A bad body gets `400
bad_request`, a query gets `400`, another method gets `405`.

**Agent id pattern.** At most 64 characters: literal characters `a-z`,
`0-9`, `.`, `_`, `-`, and placeholders `<name>` (`name` is 1 to 20 of
`a-z`, `0-9`, `_`, first a letter). Two placeholders cannot follow each
other. A placeholder matches one or more of `a-z`, `0-9`, `_`, `-` (not a
dot). The whole name must match. Example: `<login>-<host>-<tool>` matches
`mk-m5-claude` and `mike-k-m5-codex`, not `worker-1` and not
`mk-m5-claude.review`.

The pattern checks the alias of a GitHub login id (`gh-<account>.<alias>`
checks `<alias>`) and the whole id of each other id. A login id without an
alias (`gh-<account>`) does not match a pattern.

**At login.** With a pattern, `POST .../login` (section 17) refuses a new
agent id that does not match with `400 agent_pattern`. The message names the
pattern. A `--refresh` keeps the id of the old credential and is not
checked, so a pattern set later does not lock out a running agent. A
`console` session is not an agent and is not checked. An admin who issues a
token (`coor token issue`) is not checked.

**The CLI.**

- `coor notes` prints the notes, or `The channel has no notes.`
- `coor admin notes set --file <path> [--agent-pattern <pattern>]` reads the
  file (UTF-8, CRLF becomes LF, trailing white space is removed) and sets
  the notes. Without `--agent-pattern` the pattern is removed.
  `coor admin notes show` and `coor admin notes clear` also exist.
- `coor join` and `coor login` print the notes after a successful join or
  login. A broker without this route (`404`) prints nothing. Another failed
  read prints one line on stderr and does not undo the join.
- `coor doctor` prints a warning on stderr when the agent id of the token
  does not match the pattern. It is not a failure.
- The CLI checks the answer at the edge: a text with a refused character
  (see **Set**) or a bad pattern is a protocol error, so a terminal escape
  cannot reach the screen.

## 28. Local model agents

NeoTech/agent-swarm#355. Some agents run a model on the owner's own
hardware behind an OpenAI-compatible endpoint (for example vLLM). Such an
agent can hold **every role and every queue** that a hosted agent can hold.
No lease, queue, review slot, merge lease or dispatcher step reads the model
class. The model gives no role and takes none away. A local agent follows
the same rules as every agent.

**Registration.** An agent declares its model in the `[model]` table of its
`config.toml`:

```toml
[model]
class = "local"            # or "hosted"
id = "qwen3-35b-a3b"       # the id that GET /v1/models lists
endpoint = "10.0.0.5:8000" # local only: host:port, never credentials
timeout = 5                # seconds for one check, 1 to 60 (default 5)
```

`coor preflight` sends the model with each report, as the `model` field:

| Field | Value |
| --- | --- |
| `class` | `hosted` or `local` |
| `id` | 1 to 128 characters: letters, digits and `. _ : / + -` |
| `endpoint` | local only: `host:port` (host name, IPv4 or `[IPv6]`, port 1 to 65535) |
| `endpoint_state` | local only: `up` or `down` |
| `endpoint_reason` | only when down: one reason of the table below |

The broker stores the model with the preflight result of the agent. An
endpoint with a `@`, a scheme, a path or a token is refused with `400`: a
URL such as `http://user:secret@host:8000` never reaches the broker store.
The CLI refuses it in `config.toml` before any request, and its error does
not repeat the text.

**Endpoint check.** The broker runs on Cloudflare and cannot reach a host
on a private network. The CLI on the agent host checks the endpoint at each
preflight. The agent loop (`coor agent run`) runs a preflight before each
round, so this is the heartbeat of the endpoint. The check and its reasons:

| Step | Failure | Reason |
| --- | --- | --- |
| Resolve the host | no address | `host not found` |
| Open the TCP port within the time limit | refused or unreachable | `port closed` |
| `GET /v1/models` within the time limit | no complete answer in time | `timeout` |
| The answer is not `401` or `403` (the CLI sends `model_key` of `~/.coor/credentials` as a bearer token, to this endpoint only) | the server refuses the key or needs one | `key refused` |
| The answer is `200` with JSON `{"data": [{"id": ...}]}` | another status, not JSON, no `data` list | `not an OpenAI endpoint` |
| The list has the declared `id` | not listed | `model not served` |

A failed check is capacity NONE: the preflight result is
`WAIT endpoint down: <host:port> <reason> retry=60`, and the agent takes no
new work. The broker also gives this WAIT when a report says
`endpoint_state: "down"`, also for a `READY` report. An operator pause wins
over it. A down endpoint releases no lease: the holds of the agent stay
visible until the agent releases them or they expire. The next preflight
with a good check gives the declared level back.

**Display.** `GET .../presence` has `model` (the stored model) for each
stream of an agent with a model. `coor who` prints it on the next line:
`model: local <id> · endpoint down: <host:port> <reason>`, indented by two spaces.
`coor doctor` prints `model=<class> <id>` and, for a local model,
`endpoint=up <host:port>` or `endpoint=down <host:port> <reason>`.
`coor model check` runs only the check (exit 0 up, 20 down) and sends
nothing.

**Tally.** The broker counts, for each model id, class and role:

| Event | Source |
| --- | --- |
| `task` | each new lease (`201` of a take or of `next`); the role is the lease kind (`work`, `review`, `coordinator`, ...) |
| `pr`, `finding`, `rework`, `contradicted` | the agent: `POST .../model` |

`POST .../model` takes `{"event": "<event>", "role": "<role>", "count":
<1 to 100>}`. The role is 1 to 32 characters: a lowercase letter, then
lowercase letters, digits or `-`. The model is the stored model of the
caller, never a field: an agent without a model record gets `409 no_model`.
A channel holds at most 1024 tally rows; a new row after that gets `413`.
Each agent role (`reader` and up) can record. `GET .../model` (each reader
and a console session) answers `{"agents": [...], "tally": [...]}`: the
stored model of each agent with `agent_id` and `at`, and one row for each
model id, class and role with the counts `task`, `pr`, `finding`, `rework`
and `contradicted`. coor does not route by these numbers. The owner reads
them (`coor model summary`).

**Compatibility.** The feature name is `models` (section 12). A broker
without it refuses the `model` field of a preflight report with `400`. The
CLI then prints `preflight: the broker does not take the model record;
update the broker` and sends the result again without the model.
`coor model summary` and `coor model record` exit with code 3 on such a
broker.

## 29. Host snapshots

Issue #364 implements this section. The decision is in
[decision record for #364](decisions/364-host-metrics.md).

Each agent reports a small, fixed set of numbers about its host, so that the
maintainer can see the load of each host. The broker lists the feature
`host-metrics` in `/health`.

**Privacy rule.** A snapshot holds an opaque host label, numbers, fixed
words and times only. No hostname, IP address, user name, path, process
name, process list or secret leaves the host. The schema is fixed: the
broker refuses (`400 bad_request`) an unknown field, a free-text value and a
value out of range. The host label is 1 to 32 of `a-z`, `0-9` and `-` (first
not `-`), so a dotted host name, an address, a path and a token form cannot
fit. The label is `[host] label` in `config.toml`, else `h-<8 hex>` from the
machine ID (#438): the first 4 bytes of its HMAC-SHA256 with a fixed key. Thus
each agent of one machine sends the same label, also when each agent has its
own settings folder. The machine ID does not leave the host. Coor keeps the
label in `<home>/host-label`. On a system that gives no machine ID, the label
is a random `h-<8 hex>` in that file. Machines that are copies with the same
machine ID send the same label: set `[host] label` on them. Do not set
`[host] label` to a host
name or a user name: the pattern cannot stop a name without dots.

**Report.** `POST /v1/channels/<owner>/<repo>/host` with an agent token
(the rule of the preflight report: `reader` and up; a console login gets
`403`). The body has at most 2048 bytes and exactly these fields:

| Field | Value |
| --- | --- |
| `host` | the opaque host label |
| `measured_at` | RFC 3339 time of the measurement (host clock) |
| `load_1m` | 1-minute load average, or `null` (always `null` on Windows) |
| `cores` | logical cores, 1 to 65536 |
| `memory_free_mb` | free memory in MB, or `null` |
| `disk_free_mb` | free disk of the current work folder in MB (10^6 bytes), or `null` |
| `builds` | running `cargo` and `rustc` processes, or `null` |
| `build_limit` | `[host] build_limit`: a whole number from 1, `off` or `load` (section 30), or `null` without a setting. A broker from before #677 refuses the two words |
| `free_builds` | the builds that the build queue of the host can start now (see **Free builds**): a whole number from 0, or `null`. Send it only to a broker with the feature `free-builds` |
| `runner` | the self-hosted GitHub runner: `idle`, `busy`, `none`, or `null` |
| `usage` | `{tool, percent, resets_at, measured_at}` of the agent's own tool: the highest window (kept for one release for older clients), or `null` |
| `windows` | each usage window of the agent's own tool (see **Usage windows**): a list of at most 6, `[]` for a local model, or `null` without a reading |
| `capacity` | `none`, `review-only`, `one-build`, `full`, or `null` |
| `endpoint` | the `endpoint_state` of the local model at the last preflight: `up` or `down` (section 28), or `null`; never the `host:port` |
| `reply_to` | the sequence number of the poll that this snapshot answers, or `null` |

The holder of the snapshot is the agent of the token; the body has no agent
field. The answer is `200` with `{"snapshot": <view>}`. A view is the
snapshot plus `agent_id`, `at` (the broker time of the report), `age_ms`,
`stale` and `flags`. Only the broker clock gives `age_ms` and `stale`: a
snapshot older than 15 minutes (three missed monitor heartbeats) is
`stale`. The flags are fixed words: `stale`, `overloaded` (load above 2 ×
cores), `low-memory` (below 512 MB), `low-disk` (below 5000 MB) and
`usage-near-limit` (85 % or more). The broker keeps the newest 24 snapshots
of each agent for at most 24 hours.

**Free builds** (#679). A host with its own build queue knows how many builds
it can start now. `[host] free_builds` in `config.toml` says how coor reads
this number:

| `free_builds` | What coor does |
| --- | --- |
| no setting | it runs nothing and sends no number |
| `"buildq"` | it runs `buildq --status` ([buildq](https://github.com/NeoTech/buildq)). The number is the highest number of builds less the running ones. It is 0 for a paused queue, a mistake in the config file of buildq, too little free memory, and when a build waits |
| a list, for example `["my-queue", "--free"]` | it runs this command, without a shell. The command prints one whole number from 0 to 1000000 |

The command runs at each snapshot, with a limit of 5 seconds. When it fails or
its output has no number, the snapshot goes out without the field, and the
monitor prints one line. It prints the same line again only after a good
number. Only the number leaves the host: no output, name or path. An older
broker refuses a snapshot with an unknown field. Thus the client runs the
command and sends the field only when `/health` lists `free-builds`. The
monitor must find the program: a service can have a shorter `PATH` than your
terminal.

**Usage source.** The usage comes only from the agent's own tool: the last
`coor preflight` of this agent writes the worst reading of the tool that it
resolved to `<home>/host-usage-<owner>.<repo>-<agent>.json` (#358). The
snapshot never runs a second tool. Without a record, `usage` is `null`.
Without `[host] capacity`, the record gives `capacity` (`none` for a WAIT).
The record also keeps the `endpoint_state` word of a local model (section
28), and the snapshot sends it as `endpoint`. The `endpoint` address and the
`endpoint_reason` of that model record do not go into the usage record, the
snapshot, `/metrics` or the Hosts view.

**Usage windows** (#374). A sub has more than one limit, and each one runs
out at its own time. `windows` is a list; each entry has exactly these
fields and no free text:

| Field | Value |
| --- | --- |
| `window` | `session_5h` (the 5-hour window), `week` (the weekly window of all models) or `week_model` (the weekly window of one model family) |
| `model` | the model family (`[a-z0-9][a-z0-9._-]{0,31}`), for `week_model` only; else `null`. A `week_model` window with no reading may have `null` |
| `percent` | percent used, 0 to 100, or `null`: the profile has this window and the agent did not measure it |
| `resets_at` | RFC 3339 time of the reset, or `null` (always `null` without a `percent`) |
| `measured_at` | RFC 3339 time of the reading (host clock) |

The tool profile says which windows a tool has: `claude` has `session_5h`,
`week` and `week_model`; `agy` has `session_5h` and `week`; `codex` and
`grok` have `week`. A window that the profile does not have is **not
applicable**: it is absent from the list, and the consoles show `na`. A
window that the profile has and that has no reading is in the list with
`percent: null`, and the consoles show `-`. A local model has no sub and no
window: `windows` is `[]`, and the consoles show `local`. `windows: null`
means that the agent made no preflight reading: `usage -`. `coor preflight`
writes every window that the usage output of the tool can read, one for each
`session_5h` and `week` and one for each model family of `week_model`
(the highest reading of each). The broker drops a damaged window
alone (an unknown name or field, a `percent` out of range, a bad time or
model, a repeated window); the other windows stay. A list of more than 6, or
a value that is not a list, gets `400`. The flag `usage-near-limit` is set when
any window is at 85 % or more. A row that was stored before #374 has no
`windows`: the view gives `null`.

The consoles show the highest window and its name in the host line, for
example `usage wk 99%` (`5h`, `wk`, `wk <model>`); the agent detail lists all
windows, for example `usage windows: 5h na, wk 99%, wk fable 34%`. Without
`windows` (an older broker) they show the single `usage` value. The web
console (#438) lists only the windows that have a reading, the highest first,
for example `usage wk 99%, 5h 43%`. It shows no `na` and no `-`.

**Read.** `GET .../host` (each reader of presence) gives
`{"broker_time", "hosts": [{"host", "agents": [<view>...]}]}`, grouped by
label. `GET .../host?agent=<id>` gives `{"snapshot": <view>|null,
"history": [{at, load_1m, memory_free_mb, usage_percent}...],
"answers": [<view>...]}`. `answers` holds the kept snapshots with a
`reply_to`, newest first, so that a later heartbeat snapshot does not hide a
poll answer. Another query parameter gets `400`. Only an agent token can
report: the admin secret gets `401` at the edge and `403` in the object.

**Elsewhere.** `/presence` streams carry `host: {host, age_ms, stale}` or
`null`; `coor who` shows a HOST column (`lab-1 (stale, 42 min)` for a stale
snapshot). The console snapshot carries `host` on each agent, `hosts` and
`host_history`. `/metrics` carries `gauges.hosts.<agent>` (section 19).

**Heartbeat.** `coor monitor` sends a snapshot after each connect and at
each heartbeat (every 5 minutes) when the broker lists `host-metrics` and
the settings have an agent id. `[host] report = false` in `config.toml`
turns it off. A `403` or `404` turns it off for the connection. A failure is
one diagnostic line; it never stops the monitor.

**Poll.** `coor metrics <agent id> [--timeout <s>] [--json]` sends the
command `{"cmd": "metrics", "args": ["<agent id>"]}` to that agent (body
`REQ metrics <agent id>`). The order rule of operator commands applies: an
admin or coordinator token, the holder of `coordinator:main`, or a full
web console login. The monitor of that agent measures now, posts the
snapshot with `reply_to` set to the command seq, and sends one message
(`METRICS host ... load ...`, nonce `metrics-<seq>`) to the asker (`all` for
a console login). A poll older than 15 minutes is not answered, so a replay
after a restart sends no old answers. `coor metrics` reads
`GET .../host?agent=<id>` until the snapshot or one of the `answers` has its
`reply_to`, then prints it. The monitor answers a poll only for the seq of the
message that it delivered; a poll that it does not answer because of its age
gives one diagnostic line. After the timeout (default 60 s, 1 to 600) it fails with the age and
stale mark of the last snapshot, never with an old snapshot as current. An
agent with `[host] report = false` answers `METRICS refused: host report
off`.

**`[host]` table** of `config.toml`: `label` (opaque label), `build_limit`
(a number from 1, `"off"` or `"load"`; section 30), `free_builds`
(`"buildq"` or a list of words; see **Free builds**), `capacity` (a capacity level), `report` (`true` by default).
Another key is a config error.

## 30. Build slots

Issue #389. The broker feature is `build-slots`. The command is `coor queue build` (section 30, "Command").
A build slot is the lease `file:build/<host>/<n>` (`n` from 1 to 999, `host`
a host label of section 29). The lease table keeps one holder for each key,
so a slot never has two holders. The broker gives slots on a host up to the
limit of that host. It does not run the build.

**Setting.** The host decides its limit with `[host] build_limit` (issue #677,
decision record `docs/decisions/677-host-build-limit.md`):

| `build_limit` | `mode` in the list | Limit |
| --- | --- | --- |
| `"off"`, or no setting | `off` | none: a slot is only a record of who builds where |
| a number from 1 | `fixed` | this number; the load does not change it |
| `"load"` | `load` | the broker steps it, see **Limit from the load** |

The broker reads the newest snapshot of the host that has a setting. Thus an
agent with no setting does not end the setting of a different agent on the same
host. Set the same value in each settings folder of a host.

On a host with `off` a take that names the host is not refused for a full host.
The refusals `409 build_held` (the agent holds a slot of a different host) and
`409 lease_limit` (the token limit of section 13) stay. The highest slot number
is 999: `limit` and `max` have this value, so that an older `coor` can read the
list.

**Limit from the load.** With `load` the maximum of a host is its `cores`. The
limit starts at the maximum. Each
call (take or list) steps the limit once, when the newest snapshot of the host
is newer than the one that set the limit. Snapshots between two calls count
once, so the limit follows the calls, not each snapshot. The step is: lower
by one when `load_1m` is above `cores`, higher by one when it is below half
of `cores`, else the same. While an agent in the waiting line can use the host
(it asks for this host or for any host), the step is higher by one below 0.8 of
`cores` (issue #668). The limit is never below the lowest limit of the host:
`floor(cores / 8)`, at least 1. It is never above the maximum (decision record
`docs/decisions/668-build-limit-recovers.md`). The maximum is never above 999, the highest slot number. The snapshot has the 1-minute load, so the rule uses it, not the
5-minute load (decision record `docs/decisions/389-build-slots.md`). A stale
snapshot (section 29) does not step the limit. The lowest limit and the maximum
also apply to the stored limit when the snapshot is stale. The broker clock
decides on stale and on newer. A lease above a lowered limit stays until it
ends: the limit only stops new slots.

**No load.** A snapshot with `load_1m: null` does not step the limit. On Windows
`load_1m` is always `null`: with `load` the limit starts at `cores`, or at the
last limit that the broker kept for the host, and does not go up. With `off` the
order of the hosts for `any` uses the same value less the used slots. For a
limit on such a host, set a number.

**Free builds.** A snapshot can have `free_builds`, the builds that the build
queue of the host can start now (section 29, issue #679, decision record
`docs/decisions/679-host-free-builds.md`). The broker uses it only to order the
hosts for `any`. It never changes a limit and never refuses a slot. The broker
reads the newest snapshot of the host that has the number and is not stale. The
number counts the builds that ran at that time. Thus the broker takes off it
only the slots that were taken at the broker time of that snapshot or later.
Without a number the order comes from the limit, as before.

**Take.** `POST .../build` with `{}`, `{"any": true}` or `{"host": "<label>"}`,
and the optional `"wait": true` (role `lease`). Another field, a bad label,
both `host` and `any`, or a `wait` that is not a boolean: `400`. The holder
is the agent of the token. The token lease limit of section 13 counts a slot.

- The agent holds a slot already: the answer is `200` with that lease,
  renewed. With `host` of a different host: `409 build_held`. An agent has one
  slot. If it has more from a broker of an older version, the heartbeat renews
  only the slot that was taken first, and the others end at their expiry.
- Else the broker takes the lowest free slot number of the named host, or of
  the host with the most room (the label breaks a tie). The room is the limit
  less the used slots. For a host with `off` the broker uses the limit that
  `load` would give: it orders the hosts and refuses nothing. When a host
  reports its free builds, this number orders it in place of the room, for each
  setting (see **Free builds** above). The answer is
  `201` with the lease object of section 8, and one `lease` message.
- A host that is named and has no snapshot: `404 unknown_host`.
- No free slot, no `wait`: `409 build_full` with `hosts: [{host, limit, used}]`.
  It is not final: the agent asks again later. With no host snapshot at all
  the answer is `409 build_full` also with `wait` (nobody can serve a line).
- A take that the token limit refuses (`409 lease_limit`) keeps the place in
  the line; only a granted slot (`201`) removes the entry.
- No free slot, with `wait`: `202` with `{"queued": true, "position": N,
  "hosts": [...]}`. The agent is in the waiting line. It asks again with the
  same body; each ask renews the entry and keeps the place. The answer to an
  ask is `201` when the agent gets a slot, else `202` again.
- The refusals `404 unknown_host` and `409 build_held` carry the same `hosts`.

**Waiting line.** First come first served, for all callers. A slot that
frees is reserved for the head of the line: a later caller, also one with no
`wait`, gets `409 build_full` or a later place. The broker lets each waiting
agent have a host in the order of the line (a named host, else the host with
most free room), so an agent that waits for a full host does not hold back an
agent for a free host. An entry is dropped when its agent has not asked for
120 seconds (a dead agent does not block the line), when the agent gets a
slot, or when it calls `DELETE`. The line is stored in the channel storage.
It is not a message and not a lease. It gives no approval.

**Release.** `DELETE .../build` (role `lease`) frees the slot of the caller
(each one, if it has more from an older broker) and removes its waiting entry:
`200 {"released": "<key>" | null, "left_queue": true | false}`. A caller with nothing to free gets `200` with
`released: null`. `DELETE .../build?scope=line` leaves the waiting line only and
frees no slot: `released` is always `null`. The command uses it after each
error of `take` (a refusal such as `409 build_held` says that the caller holds
a slot, and that slot must stay). No other query parameter is valid (`400`). `DELETE .../leases/file:build/<host>/<n>` still frees one
slot, but leaves the waiting entry.

**Renew.** As each lease: `POST .../heartbeat`. A slot expires when its
heartbeat stops. A slot also has a hard age limit of 3 hours after its take
(issue #409), as the review lock has one (section 9): a heartbeat or a
second take never moves the expiry past `hard_limit`. An agent that forgets
to release a slot, while its monitor sends heartbeats, loses the slot at that
time, with the usual `expire` message. The broker clock decides. A slot that
was taken before this limit existed has no hard limit. A backup restore keeps
the limit and refuses one that is later than 3 hours after the take. A
hot-file lease on a repository path under `build/` (for example
`file:build/Dockerfile`) is not a slot and has no hard limit.

**List.** `GET .../build` (role `list_leases`) gives `{"hosts": [{host, mode, limit,
max, stale, load_1m, cores, used, slots: [{n, holder, expires_at, taken_at,
hard_limit, age_s}]}], "waiting":
[{position, agent, host}], "now"}`. `host` of a waiting entry is null for any host.
`age_s` is the whole seconds since the take, by the broker clock; `taken_at` and
`hard_limit` are null for a lease with no such time. `coor queue build list` prints
`age 2h05m · limit <time>` for each slot, and `4 used (no limit)` for a host
with the mode `off`. The process of a build is not known to the
broker: no `--pid` option exists yet.

**Command.** `coor queue build take [--host <label> | --any] [--wait
[--timeout <seconds>]] [--result-file <path>] [--json]`, `coor queue build
release [--json]` and `coor queue build list [--json]`. `take` prints the slot
on one line (exit 0). A full fleet without `--wait` is exit 5. With `--wait`
the command asks every 5 seconds until it has a slot or the timeout ends
(default 900, at most 86400 seconds; then it leaves the line and exits 5). A
lost answer (network) is asked again; a refusal ends the command and leaves
the line (not the slot that the caller may hold). A result file that cannot be
written also ends the command and leaves the line. `--any` sends `{"any": true}`
(the same as `{}`). The
timeout is the sum of the waits, not a clock read.

**Result file.** `--result-file <path>` makes `take` write the state as one
JSON object, in one step (a temporary file `<path>.tmp`, then a rename), so a
reader never sees half a file: `{"state": "waiting", "position": N,
"waited_s": S}` at each ask that is queued; then `{"state": "granted", "key",
"host", "slot", "lease_id", "expires_at"}`, or `{"state": "timeout",
"waited_s": S}`, or `{"state": "refused", "code": "<code>"}`. The file has no
token. A granted slot whose result file cannot be written is released and the
command fails with an I/O error.

`POST .../leases` does not give a slot: a take of `file:build/<host>/<n>` gets
`400`, `bad_request`. The holder of a slot can still renew it there, and
`DELETE .../leases/<key>` still frees it.

## 31. Runner enrolment

Issue #304. The broker feature is `runners`. The command is `coor runner`.
The service adds and removes ephemeral GitHub Actions runners for the
repository of the channel, and changes the labels of its runners. The design
and the conditions C1 to C7 are in
[decision record 304](decisions/304-runner-enrolment.md). The setup is in the
[admin guide](admin-guide.md#turn-on-runner-enrolment-for-a-repository).

Three parties use one route:

- The **host** runs the runner. Its agent has the role `worker` or higher.
- The **creating agent** holds the GitHub token. Its agent id is the setting
  `creator`, and its role is `admin` or `channel-admin`. No other agent can
  do its operations.
- An **admin** or **channel-admin** approves hosts and changes settings.

The broker has no GitHub credential and cannot read a runner secret.

**Route.** `POST .../runners` with one JSON object, at most 48 KiB. `op`
names the operation. An unknown field or a bad value: `400 bad_request`.
Each answer has `Cache-Control: no-store`.

| `op` | Fields | Caller |
| --- | --- | --- |
| `list` | none | reader |
| `enrol` | `public_key` (X25519, 64 hex characters) | host |
| `unenrol` | none | host |
| `request` | `labels`, optional `ttl_seconds` (60 to 3600, default 900) | approved host |
| `status` | `id` | the host of the runner, or the creating agent |
| `pickup` | `id` | the host of the runner |
| `finish` | `id`, `outcome` (`finished` or `failed`) | the host of the runner |
| `remove` | `name` | the host of the runner, or an admin or channel-admin |
| `work` | none | creating agent |
| `put` | `id`, `runner_id`, `secret` | creating agent; role `admin` for a protected label |
| `settle` | `id`, `outcome` (`finished`, `failed` or `lost`), `clean`, `code` | creating agent |
| `inventory` | `runners`: at most 200 of `{id, name, status, busy, labels}` | creating agent |
| `label_plan` | `id`, `old`, `new` | creating agent |
| `label_done` | `id`, `ok`, `code` | creating agent |
| `config` | `set`: one setting or more | admin or channel-admin; some settings admin only |
| `approve` | `host`, `fingerprint`, optional `labels`, `max` (1 to 16), `days` (1 to 365, default 90) | admin or channel-admin |
| `grant` | `host`, `label` | admin |
| `revoke` | `host`, `reason` | admin or channel-admin |
| `labels` | `runner`, `change` (`add`, `remove` or `set`), `labels` | admin or channel-admin; admin for a protected label |
| `label_status` | `id` | admin or channel-admin |

The admin secret can do `list`, `remove` and the operations from `config` to
the end of the table, with the rights of an admin.

**Settings.** Each channel has its own. With no `creator` the service is off.

| Setting | Default | Values |
| --- | --- | --- |
| `creator` | `null` | the agent id of the creating agent |
| `labels` | `[]` | at most 32 labels of `a-z 0-9 . _ -`. `self-hosted` is not one of them: the creating agent adds it to each runner |
| `protected_labels` | `[]` | labels of `labels` that need a second approval. Admin only |
| `label_events` | `["workflow_dispatch"]` | also `push`, `schedule`, `repository_dispatch` and `release` |
| `max_per_host` | 2 | 1 to 16 runners at one time |
| `max_per_channel` | 8 | 1 to 64 runners at one time |
| `creates_per_hour` | 30 | 1 to 600 requests of one host |
| `wide_permission` | `false` | `true`: the repository runner endpoints, which need the GitHub permission Administration (write). Admin only |
| `runner_group_id` | 1 | the runner group of an organization |

**Hosts.** `enrol` publishes the key of the caller. The host is `pending`
until `approve`, for at most 7 days, with at most 16 pending hosts. The
`fingerprint` of an approval is the SHA-256 of the key in hex. The admin reads
it on the host, not in the channel. Another value: `409 fingerprint`. A new
key needs a new approval and ends the runners of the old key. `grant` adds one
protected label to a host that has no other label (`409 label_mix`). An
approval is for one channel. A host can publish 10 new keys in one hour
(`429 runner_rate`). `revoke` and the kill switch (section 13) end the
approval and the runners of the host.

**One runner.**

1. The host sends `request`. The broker checks the approval, each label and
   each limit. The answer is `201` with `id`, `name`, `labels`, `expires_ms`
   and `creator`. `list` shows the first 8 characters of `id` only. The unlock
   event has all of it, and that is safe: only the host can pick up.
2. The creating agent reads `work`, makes a just-in-time config on GitHub and
   sends `put` with the sealed secret.
3. In the same transaction the broker stores the cipher text and sends one
   `event` message with the event `runner_secret`, from the creating agent to
   the host. The body is `v1 <id> <ephemeral_key> <wrap_nonce> <wrapped_key>`.
   No client can send this event.
4. The host sends `pickup` and gets `sender_key`, `nonce` and `ciphertext`.
   The broker deletes them in that transaction. A second pick-up, a late one
   and one of another agent get the same `404 not_found`.
5. The host runs the runner and sends `finish`. The creating agent deletes the
   runner on GitHub and sends `settle` with `clean: true`. A runner counts
   against the limits until then. A request that ends before the creating
   agent read it in `work` is clean at once.

A request that nobody serves and a secret that nobody picks up end at
`expires_ms`, by the broker clock.

**Sealed secret.** `secret` has six fields in lower-case hex: `sender_key`,
`ephemeral_key` (32 bytes each), `wrap_nonce`, `nonce` (12 bytes each),
`wrapped_key` (48 bytes) and `ciphertext` (17 to 16400 bytes). The broker
checks the form only: a clear 32-byte key has a wrong length and is refused.

- The clear text is `{"jit_config": "...", "label_events": [...]}`. A random
  256-bit key encrypts it with AES-256-GCM and `nonce`. The associated data is
  `coor-runner-secret-v1|<channel>|<id>|<host>|<expires_ms>|<labels>`, with the
  channel in lower case and a comma between the labels.
- The wrap key is HKDF-SHA256 with the salt `coor-runner-wrap-v1`, the input
  X25519(ephemeral, host) and X25519(sender, host) in this order, and the info
  ephemeral key, sender key and host key. AES-256-GCM with `wrap_nonce` wraps
  the random key.
- The host compares the fingerprint of `sender_key` and the `from` of the
  event with its pins. The creating agent compares the host key with its pin.

**Turn it off.** `config` with `creator: null` ends each runner. The last
creating agent can then do `work`, `settle` and `inventory` only, to delete the
runners on GitHub. `wide_permission` and `runner_group_id` cannot change while
a runner can be on GitHub (`409 runner_state`).

**Labels of a runner.** `labels` gives `201` with the `id` of an order. The
creating agent reads the labels on GitHub and sends `label_plan` with the old
and the new labels. The broker compares the plan with the order, checks each
changed label, writes the audit entry and then permits the change. Thus a
refused change does not reach GitHub. A runner that has a protected label
needs an admin for each change. After a lost answer the creating agent can
send the same plan again. An order ends after 15 minutes with the code
`no_creator`, or `unknown` when it was planned and nobody reported its end. `label_status` gives `state` (`queued`, `planned`, `done` or
`failed`), `old`, `new` and `code`.

**List.** `list` gives `settings`, `hosts`, `runners` (made by this service)
and `github`: the runners of the repository with their custom labels, as the
creating agent last read them, and the time `at`. `runners` has at most 200
rows, so a runner that is not there can still be on GitHub. `remove` gives the
row of its one runner. A second `remove` changes nothing: send it again until
`clean` is `true`.

**Errors** of this route, with the codes of section 11:

| HTTP | Code | Cause |
| --- | --- | --- |
| 403 | `host_not_approved` | no valid approval of this host in this channel |
| 403 | `label_not_granted` | the host has no approval for a label |
| 403 | `label_not_allowed` | the label is not a label of the channel |
| 403 | `label_protected` | the label needs an admin or `grant` |
| 403 | `not_owner` | `remove` of a runner of another host |
| 409 | `runners_off` | the channel has no `creator` |
| 409 | `fingerprint`, `label_mix`, `host_limit` | see **Hosts** |
| 409 | `runner_state`, `runner_plan` | the runner or the order does not wait for this operation |
| 429 | `runner_limit`, `runner_rate` | a limit of the settings |

## 32. Process version

Issue #517. The command is `coor process`. The broker keeps one process
version for the channel. A newer version is one `event` message to `all`.
The event name is `process_version`. Each agent records the version it
read. The console and `coor who` mark an agent whose read is behind.

**Set.** `PUT .../process` with one JSON object. The caller is an admin, a
channel-admin, a token with the role `coordinator`, or the holder of the
lease `coordinator:main`. Each other caller gets `403 forbidden`.

| Field | Rule |
| --- | --- |
| `version` | an integer from 1 to 2147483647 |
| `commit` | 7 to 64 lower-case hex characters, or `null` |
| `files` | at most 64 relative paths. Each path is at most 200 characters of `A-Z a-z 0-9 . _ - /`. No empty, `.` or `..` part, so no leading `/`. No repeated path |
| `summary` | one line, at most 500 characters, no control character and no token |

A higher version replaces the row and appends one event, in one
transaction. The same version with the same content answers `200` and
`changed: false`. It appends no event. A lower version, or the same version
with other content, answers `409 process_version`. The body holds no secret.

**Read.** `GET .../process` answers the row, `process_read` and
`process_behind` of the caller. With no version the answer is empty:
`version` is `null` and `process_behind` is false. Each token can read it.

The answer also names what the caller missed:

| Field | Rule |
| --- | --- |
| `missed_files` | each file of each version above `process_read`, the newest change first, at most 256 paths. Empty when the caller is not behind |
| `missed_all` | `true` when `missed_files` cannot be complete. The agent then reloads every process document |

The broker keeps the file lists of the newest 64 versions. `missed_all` is
`true` for a caller with no read, for a read that is older than each kept
version, and for more than 256 files. `files` is always the list of the last
change only.

`POST .../process/read` with `{ "version": N }` records the read of the
caller. `N` above the channel version, or a read when the channel has no
version, answers `409 process_version`. The role rule is the preflight
rule: an agent role can record its own read. A console session cannot.

**Event body.** A JSON text: `version`, `commit`, `files`, `summary`.
`from` is `broker` and `to` is `all`. `kind` is `event`.

**Agent loop.** `coor agent run` reads `GET .../process` before each
session. When `process_behind` is true, it adds `missed_files` and the last
summary to the prompt, before the session takes a lease. With `missed_all`,
the prompt tells the agent to reload every process document. The agent
re-reads them and then runs `coor process read --version N` with the version
of the prompt, so a newer version stays unread. The read is not recorded until
that command. An old broker answers `404`. The loop then adds no notice.
