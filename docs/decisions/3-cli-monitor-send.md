# 3: CLI `coor monitor` and `coor send`

Issue: #3. Research: NeoTech/agent-swarm#11, comment "Research 3/7" (also
5/7 and 6/7). The protocol is in `docs/protocol.md`.

The issue is `blocked` on the decisions of #1 and #2. The agent took the
recommended option of the research for each one (the working name `coor`,
WebSocket and HTTPS), as recorded in `1-repo-layout.md` and
`1-protocol-v1.md`. The entries below are the choices of this issue. The
maintainer can overrule each one.

## 3.1 Dependencies of the CLI

- **Status**: proposed.
- **Chosen**: eight direct dependencies. `Cargo.lock` pins each version.

  | Crate | Version | Licence | Use |
  |---|---|---|---|
  | `ureq` | 3.5.2 | MIT OR Apache-2.0 | HTTPS calls (send, replay) |
  | `tungstenite` | 0.30.0 | MIT OR Apache-2.0 | WebSocket (RFC 6455) for the stream |
  | `rustls` | 0.23.46 | Apache-2.0 OR ISC OR MIT | TLS for the stream |
  | `webpki-roots` | 1.0.12 | CDLA-Permissive-2.0 | root certificates |
  | `serde` | 1.0.229 | MIT OR Apache-2.0 | read `config.toml` |
  | `serde_json` | 1.0.154 | MIT OR Apache-2.0 | messages |
  | `toml` | 1.2.3 | MIT OR Apache-2.0 | read `config.toml` and `credentials` |
  | `getrandom` | 0.3.4 | MIT OR Apache-2.0 | the retry key and the reconnect jitter |

  The licences of the full tree are MIT, Apache-2.0, ISC, BSD-3-Clause,
  Unicode-3.0, CDLA-Permissive-2.0 and Unlicense. There is no copyleft
  licence that binds the binary.
- **Why**: the issue needs HTTPS, WebSocket, TLS, JSON and TOML. `ureq` and
  `tungstenite` are blocking libraries, so the CLI needs no async runtime.
  `rustls` with the `ring` provider builds on Windows, Linux and macOS with
  no system TLS library. The CLI gives `rustls` the provider by name, so no
  start-up panic is possible.
- **Dropped**: `tokio` with `tokio-tungstenite` and `reqwest` (a large tree
  for two connections); `native-tls` (OpenSSL on Linux, three different
  back ends); a hand-written TOML reader (wrong on valid TOML); the system
  root store (`rustls-native-certs`: different results on each machine).

## 3.2 `http://` only for a loopback host

- **Status**: proposed.
- **Chosen**: `worker_url` must be `https://`. `http://` is permitted only
  for `localhost` and loopback addresses. A URL with a user, a password, a
  query or a fragment is refused. The HTTPS client follows no redirect and
  uses no proxy from the environment.
- **Why**: the token is in the `Authorization` header. Clear-text HTTP, a
  redirect to a different host or a proxy can show it to a third party. The
  loopback exception lets the tests and a local `workerd` run with no
  certificate.
- **Dropped**: `http://` for each host; a flag `--insecure`.

## 3.3 The token comes only from the credentials file

- **Status**: proposed.
- **Chosen**: `coor` reads the token only from `<settings folder>/credentials`,
  which has the line `token = "..."`. There is no `--token` flag and no
  token environment variable. On Unix, `coor` refuses the file when group or
  other users have a permission bit (the mode must be 0600 or 0400). The
  error names the file and the mode, never the content. The type `Token`
  has no `Display`, its `Debug` prints `<redacted>`, and text from the
  broker is scrubbed of the token before it goes to stderr.
- **Why**: `AGENTS.md` says: store a token only in `~/.coor/credentials`
  (mode 0600) or in a Worker secret. A flag shows the token in the process
  list and in the shell history. An environment variable shows it to each
  child process.
- **Dropped**: a `--token` flag; `COOR_TOKEN`; a warning instead of a
  refusal for a wrong file mode. On Windows there are no mode bits: the
  user profile folder gives the protection, and `coor` does no check there.

## 3.4 Cursor file name and write

- **Status**: proposed. This changes `docs/protocol.md` section 5.
- **Chosen**: the cursor file is `cursor-<owner>.<repo>` in lower case.
  `coor` writes a temporary file, syncs it and renames it. A cursor file
  that is not a number is refused with a message. `--from <seq>` sets the
  position.
- **Why**: the first protocol text had `cursor-<owner>-<repo>`. Then
  `a-b/c` and `a/b-c` share one file, and one monitor can skip messages of
  the other channel. An owner name has no `.`, so the first `.` is a safe
  separator. The rename keeps the old or the new number after a crash. A
  guess after a damaged file can lose messages.
- **Dropped**: the `-` separator; a write in place; a silent start at 0 or
  at the newest message when the file is damaged.

## 3.5 A first run starts at the newest message

- **Status**: proposed. This adds text to `docs/protocol.md` section 5.
- **Chosen**: with no cursor file, the monitor asks the broker for
  `last_seq` and starts after it. `coor monitor --from 0` gives the whole
  kept log.
- **Why**: the log keeps 14 days. A new agent that runs `coor monitor
  --once` must get the next message, not a message that is 13 days old. The
  rule "no lost message" is about a restart: after the first run there is
  always a cursor.
- **Dropped**: a first run from `seq` 0.

## 3.6 Which messages the monitor prints

- **Status**: proposed. This adds text to `docs/protocol.md` section 3.
- **Chosen**: the monitor prints a message when `to` is `all`, its
  `agent_id` or `group:<g>` for a group in `groups` of `config.toml`. It
  does not print a message that its own `agent_id` sent. `--all` prints
  each message. The cursor passes each message, printed or not.
- **Why**: the protocol says that `to` selects what the monitor prints.
  Without the own-message rule, `coor send` of an agent ends the `coor
  monitor --once` of the same agent.
- **Dropped**: print each message always; a filter in the broker (the
  broker sends each message to each reader in version 1).

## 3.7 Reconnect, retry and exit codes

- **Status**: proposed.
- **Chosen**:
  - Exit codes: 0 success; 1 a failure at run time (network, broker, file);
    2 a refused command line or setting; 3 a subcommand that is not
    implemented (from #1).
  - `coor monitor` connects again for ever after a connection failure, an
    HTTP 5xx (not 501) or a 429. The wait starts at 1 s, doubles to 60 s at
    most, and has up to 25 % jitter. Each failed attempt gives one stderr
    line. The wait goes back to 1 s only after a connection that gave a
    frame.
  - `coor monitor` stops with one stderr line on an error that a new
    attempt cannot repair: HTTP 400, 401, 403, 404, 501, a bad cursor file
    or a closed stdout.
  - `coor send` makes three attempts (waits 0.5 s and 1 s) with the same
    `nonce`. Then it exits 1 with one stderr line. On success it prints the
    stored message with its `seq`.
- **Why**: Research 6/7: `monitor` reconnects with backoff and `send` exits
  non-zero when the broker is down. A refused token does not get better
  with time, and a silent retry loop hides it. The `nonce` makes a retry
  safe (no duplicate).
- **Dropped**: a retry limit for `monitor`; no retry for `send`; a retry of
  `send` with a new `nonce` (duplicates).

## 3.8 Heartbeat and a dead connection

- **Status**: proposed.
- **Chosen**: each 5 minutes the monitor sends `{"op": "heartbeat"}` and a
  WebSocket ping on the stream. If no frame comes in for two heartbeat
  times plus 15 s, the monitor closes the connection and connects again.
- **Why**: the protocol asks for the heartbeat (section 8). A TCP
  connection can die with no error. The pong of the ping shows that the
  broker is there. The Cloudflare runtime answers a ping also for a
  Durable Object that sleeps (WebSocket Hibernation API).
- **Dropped**: a heartbeat with HTTPS POST (one more connection each time);
  no check for a dead connection.

## 3.9 Bad data from the broker

- **Status**: proposed.
- **Chosen**: the monitor validates each message (the fields and limits of
  `schema/message.schema.json`, and the channel name). A message that fails
  gives one stderr line with its `seq` and the rule that failed. The line
  does not repeat the content. Then the cursor passes it. A frame that is
  not JSON gives one stderr line. A JSON object with no `seq` is ignored
  (an answer to a heartbeat). An unknown field in a valid message is kept
  in the printed line.
- **Why**: `AGENTS.md`: validate every message at the edge, and degenerate
  input gives a clean error, not a crash or a hang. If the cursor did not
  pass a bad message, the monitor would ask for it again for ever.
- **Dropped**: stop the monitor on the first bad message; print it as it is.

## 3.10 Two agents on one machine

- **Status**: proposed.
- **Chosen**: `--home <folder>` or `COOR_HOME` selects the settings folder.
  Each agent has its own folder with its own `credentials` and cursor.
  There is no lock on the cursor file.
- **Why**: Research 3/7 asks for an override "for two agents on one
  machine". The token is for one agent, so the two agents need two
  credentials files in any case.
- **Dropped**: a cursor name with the agent id (the token file is still
  shared); a lock file (it stays after a crash).
