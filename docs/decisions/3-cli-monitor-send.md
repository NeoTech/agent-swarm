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
  | --- | --- | --- | --- |
  | `ureq` | 3.5.2 | MIT OR Apache-2.0 | HTTPS calls (send, replay) |
  | `tungstenite` | 0.30.0 | MIT OR Apache-2.0 | WebSocket (RFC 6455) for the stream |
  | `rustls` | 0.23.46 | Apache-2.0 OR ISC OR MIT | TLS for the stream |
  | `webpki-roots` | 1.0.12 | CDLA-Permissive-2.0 | root certificates |
  | `serde` | 1.0.229 | MIT OR Apache-2.0 | read `config.toml` |
  | `serde_json` | 1.0.154 | MIT OR Apache-2.0 | messages |
  | `toml` | 1.2.3 | MIT OR Apache-2.0 | read `config.toml` and `credentials` |
  | `getrandom` | 0.3.4 | MIT OR Apache-2.0 | the retry key and the reconnect jitter |
  | `libc` | 0.2.191 | MIT OR Apache-2.0 | Unix only: `O_NOFOLLOW` and `geteuid()` for the `coor wrap` log (#452) |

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
  uses no proxy from the environment. With `http://`, `coor` changes the
  name `localhost` to the address `127.0.0.1` when it reads the URL. Thus a
  clear-text connection never uses a name lookup (review of PR #15).
- **Why**: the token is in the `Authorization` header. Clear-text HTTP, a
  redirect to a different host or a proxy can show it to a third party. The
  loopback exception lets the tests and a local `workerd` run with no
  certificate.
  The system resolver can give a different machine for `localhost` (a
  hosts file). Then the token would go out in clear text.
- **Dropped**: `http://` for each host; a flag `--insecure`; a check of the
  resolved addresses (the HTTPS library does its own lookup, so the check
  and the connection could see different answers); `localhost` as `::1` (a
  broker that listens only on `::1` needs the URL `http://[::1]:<port>`).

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
  A replay answer with no whole number `last_seq` is bad broker data (the
  monitor writes a diagnostic and tries again). `coor` does not read a
  missing field as 0: that would print the whole kept log without a word.
- **Dropped**: a first run from `seq` 0; `last_seq` 0 for a missing field.

## 3.6 Which messages the monitor prints

- **Status**: proposed. This adds text to `docs/protocol.md` section 3.
- **Chosen**: the monitor prints a message when `to` is `all`, its
  `agent_id` or `group:<g>` for a group in `groups` of `config.toml`. It
  does not print a message that its own `agent_id` sent. `--all` prints
  each message. The cursor passes each message, printed or not.
- **Why**: the protocol says that `to` selects what the monitor prints.
  Without the own-message rule, `coor send` of an agent ends the `coor
  monitor --once` of the same agent.
  `all` is not an agent id: `agent_id = "all"` is refused, and a message
  with `from: "all"` is bad data. An agent with that id could not get a
  message for it alone.
- **Dropped**: print each message always; a filter in the broker (the
  broker sends each message to each reader in version 1).
- **Open for #6**: the broker must also refuse `all` when it issues a token.
  This PR changes only the CLI and one sentence of `docs/protocol.md`.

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
  - When `coor send` fails and the broker can have the message (no answer,
    HTTP 5xx or 429), the stderr line shows the `nonce`. The caller runs
    the same command again with `--nonce <key>`. The broker then answers
    with the stored message, and there is no duplicate. `--nonce` takes 8 to
    64 characters of `A-Z a-z 0-9 _ -`. If the broker answers with a
    different message for the key, `coor send` exits 2: it does not report
    a message that the broker did not store.
- **Why**: Research 6/7: `monitor` reconnects with backoff and `send` exits
  non-zero when the broker is down. A refused token does not get better
  with time, and a silent retry loop hides it. The `nonce` makes a retry
  safe (no duplicate).
  The `nonce` is not a secret. Without it on stderr, a caller that runs
  `coor send` again after exit 1 makes a duplicate (review of PR #15).
- **Dropped**: a retry limit for `monitor`; no retry for `send`; a retry of
  `send` with a new `nonce` (duplicates); a `nonce` that `coor` keeps in a
  file between two runs (one more state file, and the caller still must
  say which message it sends again).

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
  `schema/message.schema.json`, and the channel name). There are two
  classes of failure:
  - **Malformed** (a rule of version 1 is broken: a missing field, a bad
    `from`, a body that is too long). No build of `coor` can read it. It
    gives one stderr line with its `seq` and the rule that failed. The line
    does not repeat the content. Then the cursor passes it.
  - **Unsupported** (`v` is a number other than 1, or `kind` is a string
    that this build does not know). A newer `coor` can read it. The monitor
    stops with exit code 1 and one stderr line ("update coor"). The cursor
    does not pass the message. The version is checked before each other
    field. `--from <seq>` lets the operator pass the message by hand.

  A frame that is not JSON gives one stderr line. A JSON object with no
  `seq` is ignored (an answer to a heartbeat). An unknown field in a valid
  message is kept in the printed line.
- **Why**: `AGENTS.md`: validate every message at the edge, and degenerate
  input gives a clean error, not a crash or a hang. If the cursor did not
  pass a malformed message, the monitor would ask for it again for ever.
  An unsupported message is different: after a broker upgrade, an old
  `coor` that passed each new message would lose them for good, because
  the update of `coor` does not move the cursor back. That breaks "no lost
  message" (review of PR #15).
- **Dropped**: stop the monitor on the first malformed message; print a bad
  message as it is; pass an unsupported message with a diagnostic (the
  first form of this entry).

## 3.10 Two agents on one machine

- **Status**: proposed.
- **Chosen**: `--home <folder>` or `COOR_HOME` selects the settings folder.
  Each agent has its own folder with its own `credentials` and cursor.
  One cursor has one monitor: `coor monitor` takes an advisory lock of the
  operating system (`std::fs::File::try_lock`) on
  `cursor-<owner>.<repo>.lock` before it reads the cursor. A second monitor
  on the same folder and channel exits 2 with one line. This is also true
  for `--once` and `--all`. If the file system cannot lock, the monitor
  stops with an error. It does not run without the lock.
- **Why**: Research 3/7 asks for an override "for two agents on one
  machine". The token is for one agent, so the two agents need two
  credentials files in any case. Without a lock, a `coor monitor --once`
  next to a long-running monitor moves the cursor past a message, and the
  long-running monitor never prints it after a reconnect (review of PR
  #15). The operating system releases the lock when the process ends, also
  after a crash. The empty lock file stays, and that is harmless.
- **Cost**: the CLI needs Rust 1.89 or later (`rust-version` in
  `cli/Cargo.toml`). There is no new dependency.
- **Dropped**: a cursor name with the agent id (the token file is still
  shared); a lock file whose existence is the lock (it stays after a
  crash); no lock (the first form of this entry); a crate for file locks
  (the standard library has the call).

## 3.11 The mode of the settings folder

- **Status**: proposed.
- **Chosen**: `coor` makes the settings folder with the mode 0700. If the
  folder is there and group or other users have a permission bit, `coor
  monitor` writes one diagnostic line and continues.
- **Why**: the token is safe, because the mode of `credentials` is checked
  (3.3). A different user that can write in the folder can change the
  cursor file, and a warning shows that.
- **Dropped**: a refusal (a folder that the user made with 0755 is common,
  and the token is not at risk).

## 3.12 Decisions that wait for the maintainer

Each entry of this file is "proposed". These three change what a user or a
later issue sees, so they are named here: proposed - waits for the
maintainer. The code is on the recommended option.

1. **A message of a newer protocol stops the monitor (3.9).** The
   alternative is to pass it with a diagnostic. Recommended: stop, because
   a passed message is lost for good.
2. **Rust 1.89 as the minimum version (3.10).** The alternative is a lock
   crate for older compilers. Recommended: the standard library.
3. **`all` is reserved in the protocol (3.6).** `docs/protocol.md` section 3
   has one new sentence. The broker rule belongs to #6.
