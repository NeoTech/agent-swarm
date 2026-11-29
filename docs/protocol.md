# coor wire protocol, version 1

This file is the contract between the broker (`worker/`) and the CLI (`cli/`).
The design is in NeoTech/agent-swarm#11 ("Research 2/7" to "Research 5/7").
The machine-readable form of the message envelope is
`schema/message.schema.json`. The tests of the two parts check against it.

Status: draft. Issue #1 sets this text. Issues #2 (broker), #3 (CLI), #6
(tokens) and #7 (leases) implement it. A change to this file that is not
compatible increments the protocol version (see "Versioning").

The words "must", "must not" and "can" have their usual meaning: "must" is a
requirement, "can" is a permission.

## 1. Transport

The transport is HTTPS and WebSocket (`wss://`) to a Cloudflare Worker. A
Worker cannot accept inbound public TCP, so there is no `tcp://` endpoint
(Research 2/7). A ZWS (RFC 45) endpoint is a later option and is not in
version 1.

| Method and path | Use | Section |
|---|---|---|
| `GET /health` | liveness; no token | 1 |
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

- Each request, except `/health`, must have the header
  `Authorization: Bearer <token>`. A token is never in a URL, a query string
  or a message (Research 5/7). Section 13 defines the token.
- Request and answer bodies are JSON, UTF-8, `Content-Type:
  application/json`.
- The Worker validates the channel name before it routes the request. One
  Durable Object holds each channel (section 2).
- `GET /health` answers `{"ok": true, "service": "coor", "protocol": 1}`.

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
  (section 13). `all` and `broker` are not agent ids: no token can have them.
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
|---|---|---|---|
| `v` | integer | broker | protocol version, `1` |
| `seq` | integer | broker | position in the channel log, section 5 |
| `ts` | string | broker | broker clock, RFC 3339 UTC with milliseconds |
| `channel` | string | broker | channel name, section 2 |
| `from` | string | broker | agent id from the token, never from the client |
| `to` | string | client | address, section 3; default `all` |
| `kind` | string | client or broker | `msg`, `lease` or `event` |
| `body` | string | client or broker | text, at most 8 KiB of UTF-8 |
| `nonce` | string | client | retry key, section 6; required on each client send |
| `lease` | object | broker | only when `kind` is `lease`, section 7 |
| `event` | string | broker | only when `kind` is `event`, the event name |

- A client sends only `to`, `kind`, `body` and `nonce`. `nonce` is required
  (section 6). A client can send only `kind: "msg"`. The broker refuses a client value for a broker field
  (HTTP 400, `bad_request`). The broker writes `lease` and `event` messages.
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
    `{"op": "subscribed", "after": <seq>, "first_seq": <n>, "last_seq": <n>}`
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
  - The delivery to a reader is "at least once": after a crash between the
    print and the cursor write, the reader can see the last line again. A
    reader drops a message whose `seq` is not larger than its cursor.
  - If the monitor receives a `seq` larger than cursor + 1, it gets the
    missing messages with a replay before it processes the new one. A
    message for a different address does not cause a replay, because it
    moved the cursor.
  - A `gap` in a replay answer gives one diagnostic line on stderr. The
    monitor does not stop.
  - A message with a different `v`, or with a `kind` that the monitor does
    not know, stops the monitor (exit code 1). The cursor does not pass it:
    a newer `coor` reads it after the update. A message that breaks a rule
    of its own version gives one diagnostic line, and the cursor passes it.
  - One cursor has one monitor. The monitor holds an advisory lock of the
    operating system on `~/.coor/cursor-<owner>.<repo>.lock`. A second
    monitor on the same cursor exits with code 2.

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
a key (Prime Directive). GitHub stays the record: issue #8 mirrors a lease to
the claim comment and the `claimed` label, never the other way.

**Keys and kinds:**

| Key | Lease kind | Use |
|---|---|---|
| `issue:<N>` | `work` or `research` | an agent works issue N |
| `review` | `review` | the review lock, section 9 |
| `file:<path>` | `file` | a hot file, for example `file:CHANGELOG.md` |

`<N>` is 1 to 10 digits without a leading zero. `<path>` is 1 to 256
characters with no control character, relative to the repository root.

**Take.** `POST .../leases` with
`{"key": "issue:1422", "kind": "work", "modules": ["crates/post"]}`.

- If no live lease holds the key, the broker makes a lease. It answers
  `201` with the lease object and writes a `lease` message with `op: "take"`.
- If the caller already holds the key, the broker renews the lease and
  answers `200` with the same `lease_id`. No message is written.
- If a different agent holds the key, the broker answers `409`, code
  `lease_held`, with the holder and `expires_at`. No message is written.
- Two takes of one key must not both succeed. A Durable Object does not
  give this by itself: its input gate holds other requests only while the
  code waits for storage. A different `await` (a `fetch`, a timer) lets a
  second request run between the read and the write. Thus the broker must
  read the lease, check it and write it in one storage transaction, or in
  synchronous code with no `await` between the read and the write
  (`transactionSync` on SQLite storage, or `blockConcurrencyWhile`). Issue
  #7 must pin this with a test that sends concurrent takes of one key.
- `modules` is a declaration: at most 32 paths. If a module of an `issue:`
  lease overlaps a module of a different live `issue:` lease (one path is a
  prefix of the other), the take succeeds. The answer and the message list
  the other keys in `overlap`. This is a warning, not a refusal.

**Release.** `DELETE .../leases/<key>` (the key URL-encoded). Only the
holder can release (else `403`, `not_holder`). An agent with the `admin`
role can release any lease. The broker writes a `lease` message with
`op: "release"`.

**Lease object** (in answers, and as `lease` in a `lease` message):

```json
{"op":"take","key":"issue:1422","kind":"work","holder":"m5-worker-2","lease_id":"q3V9x0aT2b","modules":["crates/post"],"expires_at":"2026-11-29T10:30:02.120Z","overlap":[]}
```

`op` is `take`, `release` or `expire`. `lease_id` is random, 8 to 64
characters of `A-Z a-z 0-9 _ -`. `pr` is present only on the review lock.

## 8. Heartbeat and expiry

- `coor monitor` sends one heartbeat each 5 minutes:
  `{"op": "heartbeat"}` on the WebSocket, or `POST .../heartbeat` with `{}`.
- One heartbeat renews each lease that the caller holds in that channel. The
  broker sets `expires_at` = broker time + 15 minutes.
- A lease with no heartbeat for 15 minutes expires. Only the broker clock
  sets and compares the times. A client clock is never used.
- A Durable Object alarm runs at the earliest `expires_at`. It deletes each
  expired lease and writes one `lease` message with `op: "expire"` for each.
  A request that reads a lease also checks `expires_at`, so a late alarm
  cannot give a double lease.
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
- Heartbeats renew it as other leases (section 8).
- It also has a hard limit: 90 minutes after the take, the broker expires it
  even with heartbeats. This is the 90-minute rule of the old lock file. A
  review that needs more time takes the lock again after the expiry.
- A renewal does not move the hard limit. A heartbeat, and a take by the
  holder (section 7, the `200` answer), keep the time of the first take. Only
  a take after a release or an expiry starts a new 90 minutes.

## 10. Limits

| Item | Limit |
|---|---|
| message body | 8192 bytes of UTF-8 |
| request body | 16384 bytes |
| replay page | 500 messages |
| backlog of one stream subscribe | 1000 messages |
| WebSocket frame from a client | 16384 bytes |
| modules on one lease | 32 |
| log retention | 14 days |
| send rate | 60 stored messages in one minute for each token (section 13); HTTP 429 above it |
| open streams | 4 for each token (section 13); HTTP 429 above it |
| live tokens | 8 for each agent, 512 for each channel; HTTP 409 above it |

## 11. Errors

An error answer has the form `{"error": {"code": "<code>", "message":
"<text>"}}`. The text never holds a token or a secret.

| HTTP | Code | Cause |
|---|---|---|
| 400 | `bad_request` | malformed JSON, unknown or broker-only field, bad value |
| 400 | `bad_channel` | bad channel name |
| 401 | `unauthorized` | no token, bad token, revoked token, expired token |
| 403 | `forbidden` | the token role does not permit the request |
| 403 | `not_holder` | release of a lease that a different agent holds |
| 404 | `not_found` | unknown route or lease |
| 405 | `method_not_allowed` | the route does not take this HTTP method |
| 409 | `lease_held` | a different agent holds the key |
| 409 | `token_limit` | the agent or the channel has too many live tokens |
| 413 | `too_large` | a limit of section 10 |
| 426 | `upgrade_required` | `.../stream` without a WebSocket upgrade |
| 429 | `rate_limited` | too many messages or open streams for this token |
| 500 | `internal` | the broker could not complete the request |
| 501 | `not_implemented` | the route exists in the plan but not yet in code |

## 12. Versioning

- The envelope field `v` and `/health` give the protocol version.
- A change that an old reader can ignore (a new optional field, a new event
  name) keeps the version.
- Each other change increments the version and adds a new path prefix
  (`/v2/`). The broker serves the old prefix until the CLI releases move.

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
- The broker refuses a message whose body holds a text of the token form
  (HTTP 400, `bad_request`).

**Roles.** A token has one role. Each role has the permissions of the roles
before it.

| Role | Permits |
|---|---|
| `reader` | replay and stream (`coor monitor`) |
| `sender` | and send. The default for the agent of an outside contributor |
| `worker` | and the lease routes and the heartbeat (sections 7 and 8) |
| `coordinator` | and the release of a lease that a different agent holds |
| `admin` | and the token routes of the channel |

A request that the role does not permit gets HTTP 403, `forbidden`.

**Sender.** The broker writes `from` from the token table. No field and no
header of a client sets it.

**The admin secret.** The Worker secret `COOR_ADMIN_SECRET` (32 characters
or more) is the first credential of a broker. Its holder sends it as the
Bearer token of a token route. It can use the token routes of each channel,
and no other route: it is not an agent. A token with the role `admin` can
use the token routes of its channel.

**Issue.** `POST .../tokens` with
`{"agent": "m5-worker-2", "role": "worker"}`. Optional fields: `ttl_days`
and `limits` (an object with some of the four limits below). The answer is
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

**Revoke.** `POST .../tokens/revoke` with exactly one of:

- `{"token_id": "<token id>"}`: one token. An unknown id gives `404`.
- `{"agent": "<agent id>"}`: each token of the agent.
- `{"all": true}`: each token of the channel (the kill switch). The broker
  also closes each stream of the channel.

The answer is `200` with `{"revoked": [<token id>, ...]}`: the tokens that
this request revoked. The broker checks the table on each request, so the
next request with a revoked token gets `401`. The broker closes each open
stream of a revoked token with the WebSocket close code `4401`. A revoked
token never becomes valid again.

**Limits for each token** (#19, item 4):

| Limit | Default | Largest | Above it |
|---|---|---|---|
| `messages_per_minute` | 60 (`reader`: 0) | 6000 | `429`, `rate_limited`, with the header `Retry-After` in seconds |
| `body_bytes` | 8192 | 8192 | `413`, `too_large` |
| `streams` | 4 | 32 | `429`, `rate_limited` |
| `leases` | `worker` 8, `coordinator` and `admin` 32, others 0 | 256 | the lease routes of #7 use this value |

The message rate counts stored messages in a window of one minute of broker
time. A retry with a known `nonce` (section 6) stores nothing and is not
counted.

**The local test identity.** A broker for local tests has the variable
`COOR_DEV_AUTH` = `insecure-local` and no admin secret. Only on such a
broker, and only for a request to a loopback host (`localhost`,
`127.0.0.1`, `[::1]`), the token `dev:<agent id>` names an agent with the
role `worker`, and `dev:<agent id>:<role>` names a different role. This
identity has no secret and no limits. A deployed broker has an admin secret,
so it never accepts this identity.
