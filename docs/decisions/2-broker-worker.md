# 2: broker Worker

Issue: #2. Research: NeoTech/agent-swarm#11, comments "Research 2/7",
"Research 4/7" and "Research 5/7". The protocol is in `docs/protocol.md`.

The maintainer has not yet answered the transport decision of #2. The agent
took the recommended option of the research. The maintainer can overrule each
entry.

## 2.1 Transport

- **Status**: proposed.
- **Chosen**: WebSocket for the stream and HTTPS for send and replay, to one
  Durable Object for each channel. The record is in
  `docs/decisions/1-protocol-v1.md` ("Transport").
- **Why**: Research 2/7. A Worker cannot accept inbound public TCP.
- **Dropped**: MQTT (the maintainer asked "Should this be MQTT??" on #2).
  MQTT over raw TCP has the same limit as zmq: no inbound TCP on a Worker.
  MQTT over WebSocket is possible, but the Worker must then contain an MQTT
  broker (sessions, QoS states, topic filters), and the CLI needs an MQTT
  client. The log with `seq` and a cursor gives the same "no lost message"
  result with less code. An MQTT endpoint on the same object stays a later
  option, as ZWS does.
- **Dropped**: raw `tcp://` zmq, Spectrum, a VM (Research 2/7).

## 2.2 Storage: SQLite in the Durable Object, one transaction for each message

- **Status**: proposed.
- **Chosen**: the log is a SQLite table in the Durable Object (`messages`,
  key `seq`). A row `last_seq` in the table `meta` is the counter. The insert
  and the counter change in one `transactionSync`. The broker makes the
  answer after the write. The runtime holds the answer and the WebSocket
  frames until the write is durable (the output gate of Durable Objects).
- **Why**: the Prime Directive: a message is in the log with its `seq` before
  the sender gets an answer. A counter of our own does not go back when
  retention deletes all rows, so a `seq` is never used two times.
- **Dropped**: `MAX(seq) + 1` (it starts again after a full delete);
  `AUTOINCREMENT` (it uses an internal SQLite table that we do not control);
  the key-value storage API (no range query for the replay).

## 2.3 The broker time never goes back

- **Status**: proposed.
- **Chosen**: the `ts` of a message is the larger of the broker clock and
  the `ts` of the message before it.
- **Why**: then the messages that are older than 14 days are always one
  prefix of the sequence. Retention deletes a prefix, and the gap report is
  one range.
- **Dropped**: the raw clock value (a clock step could delete a message from
  the middle of the log).

## 2.4 Identity before the tokens of #6

- **Status**: replaced by `6-agent-tokens.md` (entries 6.1, 6.4 and 6.8).
- **Chosen**: the Worker reads the Bearer token in one module
  (`worker/src/auth.ts`). Until #6 adds the signed token, the broker refuses
  each request to a channel with HTTP 401. A local test mode exists: with the
  variable `COOR_DEV_AUTH` set to `insecure-local`, the token
  `dev:<agent id>` names the agent. The tests use this mode.
- **Why**: the protocol says that the broker sets `from` from the token. A
  broker without a token check must not accept messages on a public address
  (Research 5/7). Thus the default is closed. The test identity has no
  secret, so no secret is in a test fixture.
- **Dropped**: an open broker until #6 (anyone could write to a channel); a
  `from` field from the client (the protocol forbids it); the HMAC token now
  (it is the work of #6).
- **Risk**: a person can set `COOR_DEV_AUTH` on a deployed broker. Issue #6
  must delete this mode or keep it out of the release bundle. Entry 2.8
  limits the risk in code.

## 2.8 The local test identity only on a loopback host

- **Status**: replaced by `6-agent-tokens.md` (entry 6.8). The loopback rule stays.
- **Chosen**: the broker accepts the token `dev:<agent id>` only when
  `COOR_DEV_AUTH` is `insecure-local` and the host of the request URL is
  `localhost`, `127.0.0.1` or `[::1]`. On each other host the answer is
  HTTP 401, with or without the variable.
- **Why**: the review of PR #13 found that the variable on a deployed broker
  lets each caller post as each agent id. A deployed Worker gets requests
  only for its public host names, so the variable has no effect there. The
  local tests (Miniflare) use `http://localhost`.
- **Dropped**: only a rule that the installer of #4 does not set the
  variable (a person can still set it by hand); a build flag that removes
  the mode from the bundle (the repository has no bundle step yet; #6 can
  do it when it replaces this module).
- **Not exercised**: a local server that a tunnel shows on a public host
  name and that rewrites the request URL to `localhost`. The mode stays
  "local tests only".

## 2.9 Review fixes of PR #13

- **Status**: proposed.
- **`nonce` is required.** PR #12 changed the protocol: a send without
  `nonce` is refused (`docs/decisions/1-protocol-v1.md`, "Retry key
  `nonce`"). This branch merged that branch, and the send parser now
  refuses a missing `nonce` with HTTP 400. The log module still stores a
  message without `nonce`, for the `lease` and `event` messages that the
  broker writes (#7).
- **One subscribe for each stream.** A second subscribe on a live stream is
  refused (`bad_request`). Dropped: a second backlog (it repeats frames for
  the reader); a silent ignore. `docs/protocol.md` section 5 has the rule.
- **The frame limit counts bytes of UTF-8**, as the body limit does.
  Before, it counted UTF-16 units.
- **The alarm handler always sets the next alarm.** It does not ask
  `getAlarm()` first. Not exercised in workerd: an alarm that fires. A send
  and a replay also delete old messages.
- **A retry with a known `nonce` and a different body or `to`** gives one
  `console.warn` line with the sender and the stored `seq`. The line has no
  message text and no nonce. The answer stays the stored message
  (protocol section 6).
- **The bounded body read is its own module** (`worker/src/body.ts`), so a
  unit test pins the 413 answer for a body without Content-Length.
- **The top-level error log line has the error name only**, as PR #12
  decided: an error message could hold request data.

## 2.5 Validation in the Worker, state in the object

- **Status**: proposed.
- **Chosen**: the Worker validates the channel, the token, the route, the
  method, the size, the UTF-8 and the JSON fields. Then it sends a new
  internal request to the object. The object does not get the client
  request or its headers. The object validates the WebSocket frames, because
  they do not go through the Worker.
- **Why**: "Validate every message at the edge" (`AGENTS.md`). A refused
  request does not wake the Durable Object, so it costs no object request.
- **Dropped**: validation only in the object.

## 2.6 Stream control frames and the backlog limit

- **Status**: proposed.
- **Chosen**: the broker sends the control frames `subscribed` and `error`
  (protocol section 5). One subscribe sends at most 1000 kept messages. With
  a longer backlog the broker refuses the subscribe (`too_large`) and the
  reader uses the replay first. A subscribe with `after` larger than
  `last_seq` is refused.
- **Why**: the object sends the backlog and sets the reader to "live" in one
  step with no wait, so no message can go between the two. A limit keeps
  that step small (at most about 8 MiB). The `subscribed` frame tells the
  reader about a gap. A cursor in front of the log (for example after a new
  install of the broker) would make the reader drop each new message, so the
  broker refuses it visibly.
- **Dropped**: a backlog without a limit (memory and CPU time of the
  object); silence for a bad frame; a close of the socket for each bad frame.

## 2.7 Other choices

- **Status**: proposed.
- The WebSocket uses the Hibernation API (Research 2/7). The reader state
  (agent id, subscribed) is the attachment of the socket.
- A WebSocket `heartbeat` frame and the lease routes answer
  `not_implemented` until #7.
- HTTP 405 `method_not_allowed` is a new error code in the protocol.
- A body with bad UTF-8 or a NUL character gives HTTP 400, not 413.
- The replay refuses each unknown query parameter.
- A Durable Object alarm deletes old messages. A send and a replay also
  delete them, so a late alarm does not show an old message.
- The log tests use `node:sqlite` (part of Node.js 22.5 and later) with a
  test clock. No new dependency.
