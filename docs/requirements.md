# What coor needs

This file lists what a team must have before it installs `coor`. Each number
comes from the code at the commit of this file. The source file is named for
each fact, so a reader can check it. Where the code does not decide a point,
this file says so.

Status of the parts (read this first):

- `coor monitor`, `coor send` and `coor lease` work.
- `coor install`, `coor token`, `coor next` and `coor skill` are not
  implemented in old builds. Those builds exit with code 3. In a current
  build, code 3 means that the broker does not list a feature that the
  command needs (docs/protocol.md, section 12).
- The broker accepts no real token yet (#6). It accepts only the local test
  identity (see "Accounts and tokens"). No deployed broker can serve a team
  today.

## 1. Network

### What the CLI connects to

| Item | Fact | Source |
| --- | --- | --- |
| Direction | Outbound only. The CLI opens each connection. An agent machine needs no inbound port. | `cli/src/http.rs`, `cli/src/stream.rs` |
| Address | One `worker_url`. The scheme is `https://`. | `cli/src/endpoint.rs` |
| Port | 443, unless `worker_url` has a port (`https://host:8443`). | `cli/src/endpoint.rs` |
| Protocols | HTTPS for send, replay and leases. A WebSocket over TLS (`wss://`) for the monitor stream. Both go to the same host and port. | `cli/src/endpoint.rs` |
| Plain HTTP | Permitted only for a loopback host: `localhost`, `127.0.0.1` or `::1` (any `127.x.y.z`). The scheme is then `http://` and `ws://`, and the default port is 80. The name `localhost` is replaced by `127.0.0.1`, with no name lookup. | `cli/src/endpoint.rs` |
| Address forms refused | A user or password, a query, a fragment, port 0, `http://` for a host that is not loopback. | `cli/src/endpoint.rs` |
| Redirects | Not followed. The `Authorization` header goes only to the configured host. | `cli/src/http.rs` |
| TLS | rustls with the `ring` provider, TLS 1.2 and 1.3. The trust roots are the built-in `webpki-roots` list. The system certificate store is not used. | `cli/Cargo.toml`, `cli/src/stream.rs` |
| DNS | The system resolver finds the broker host (`https://` only). | `cli/src/stream.rs` |

A firewall that allows outbound TCP to the broker host on port 443 is enough.
The WebSocket upgrade must pass: a proxy that blocks it stops `coor monitor`.

### Proxy

`coor` does not support a proxy. The code decides this on purpose:

- The HTTPS client is built with `proxy(None)` (`cli/src/http.rs`). It reads
  no `HTTPS_PROXY`, `HTTP_PROXY` or `ALL_PROXY` variable.
- The stream opens a direct TCP connection with `TcpStream::connect_timeout`
  (`cli/src/stream.rs`). It has no `CONNECT` step.

A network that allows outbound traffic only through a proxy cannot run
`coor` today. This needs a decision of the maintainer. No issue exists for
it at this commit.

### Time

- TLS needs a system clock that is correct to within the validity period of
  the broker certificate. A clock that is far wrong makes the TLS handshake
  fail.
- Lease times use only the broker clock. A client clock is never used and a
  request carries no client time (`docs/protocol.md`, section 8). A wrong
  clock on an agent machine does not change a lease.

### Local or LAN broker

- The repository has no command and no config file that starts a local
  broker. The tests start the Worker in `workerd` through Miniflare
  (`worker/test/support/broker.mjs`). The helper binds `127.0.0.1` with port
  0, so the system picks a free port, and only when a test sets `listen`.
- There is no default port in the code and no setting to change it. The
  example port 8787 appears only in unit tests of the address parser
  (`cli/src/endpoint.rs`).
- A broker on a LAN cannot be reached with `http://`, because the CLI
  refuses a plain address that is not loopback. A LAN broker needs `https://`
  with a certificate from the built-in trust roots. The rules for a LAN broker are open work in the security issue #19.

## 2. Platforms

| Platform | State |
| --- | --- |
| macOS arm64 | The CLI is built and tested here by the maintainer's agents. |
| Linux x86_64, Linux arm64 | The code has no platform-specific part except the file mode check (Unix). Not tested by an agent at this commit. |
| Windows x86_64 | The code has Windows branches for the access list check (below) and for the headless agent loop and its service ([agent](agent.md#windows)). The CI runs the tests on `windows-latest`. |

The repository has no CI and no release build at this commit. No binary is
published. A user builds `coor` from the source (section 3).

### Private credentials file, with and without Unix file modes

- Unix (`cfg(unix)`): `coor` reads `~/.coor/credentials` only if no group or
  other bit is set. A mode such as 0644 gives a configuration error with the
  text `chmod 600`. The check is `mode & 0o077 != 0`
  (`cli/src/secret_permissions.rs`). `coor` does not set the mode of this
  file: the user does.
- Windows (`cfg(windows)`): `coor` reads the access list of the open file.
  It refuses the file if an entry gives read access to a user other than
  the owner, SYSTEM or the local Administrators. A file that `coor` makes
  gets a protected owner-only list before the first write.
  `coor doctor --fix-permissions` sets that list on the credential files of
  the settings folder (`cli/src/secret_permissions/windows.rs`).
- The settings folder: on Unix, `coor` makes a new folder with mode 0700 and
  warns on stderr if an existing folder has a group or other bit
  (`cli/src/cursor.rs`). On Windows there is no check.
- The cursor lock uses `std::fs::File::try_lock`. It works on all three
  platforms (Rust 1.89 and later).

## 3. Toolchain to build

| Item | Fact | Source |
| --- | --- | --- |
| Rust edition | 2021 | `Cargo.toml` |
| Minimum Rust version | 1.89, set as `rust-version` in `cli/Cargo.toml`. Cause: `std::fs::File::try_lock` is stable from 1.89. | `cli/Cargo.toml` |
| Rust version tested | The latest check of this file used `rustc 1.100.1` and `cargo 1.100.1`. The version 1.89 itself was not built for this file. The `rust-version` line was not changed. | this commit |
| Python 3 | Required only for the hidden terminal prompt test on Linux and macOS. Run `python3` from the command search path. | `cli/tests/common/hidden_prompt.py` |
| Node.js | 22.13 or later (`engines.node` in `worker/package.json`). Tested with Node v26.13.1. | `worker/package.json` |
| npm | The version that comes with Node. Use `npm ci`: `worker/package-lock.json` pins each package. | `worker/package-lock.json` |
| TypeScript | 5.9.3 (pinned) | `worker/package.json` |
| Miniflare | 4.20260730.0 (pinned). It runs `workerd` locally. | `worker/package.json` |
| Worker types | `@cloudflare/workers-types` 5.20260730.1 (pinned) | `worker/package.json` |
| Worker compatibility date | `2026-07-01`, set in the test helper. No deploy file exists yet. | `worker/test/support/broker.mjs` |
| C compiler | Not needed by the code of `coor`. TLS uses `rustls` with `ring`, which builds its own C and assembly parts, so a C compiler can be needed on a platform that has no ready build. Not checked on all platforms. | `cli/Cargo.toml` |

Commands (also in `README.md`):

```bash
cargo test -p coor
cargo clippy -p coor --all-targets -- -D warnings
cd worker && npm ci && npm test
```

The Rust dependencies are `getrandom`, `rustls`, `serde`, `serde_json`,
`toml`, `tungstenite`, `ureq` and `webpki-roots`, with their licences in
`docs/decisions/3-cli-monitor-send.md`. `x25519-dalek` (BSD-3-Clause) is for
`coor runner` only (`docs/decisions/304-runner-enrolment.md`, section 13.12).
The exact versions are in `Cargo.lock`.

## 4. Accounts and tokens

### Cloudflare

- A Cloudflare account is needed to run the broker. It uses Workers and one
  Durable Object class (`Channel`) with SQLite storage
  (`durableObjects: { CHANNEL: { className: "Channel", useSQLite: true } }`
  in `worker/test/support/broker.mjs`). One object serves one channel.
- The code does not state the plan limits (request count, storage, CPU
  time, WebSocket count). The repository holds no measurement of them. The
  note "the free plan is enough for about 10 agents" in
  `.claude/skills/cloudflare-broker/SKILL.md` is an estimate and is not
  measured.
- The minimum scope of the Cloudflare API token that `coor install` needs is
  not decided. `coor install` is not implemented (#4).
- The repository has no `wrangler` file. The upload of a Durable Object
  Worker through the REST API is not tested yet (see the skill
  `cloudflare-broker`).

### Broker tokens

- Channel requests need `Authorization: Bearer <token>`. Keep tokens out
  of URLs, queries and messages (`docs/protocol.md`, section 1).
- The signed token is not implemented (#6). Until then, the broker refuses
  each caller with HTTP 401, except in one test mode: if the variable
  `COOR_DEV_AUTH` is `insecure-local`, the token `dev:<agent id>` names the
  agent. This mode has no secret. The broker accepts it only when the host of
  the request is `localhost`, `127.0.0.1` or `[::1]`, so a deployed broker
  never accepts it (`worker/src/auth.ts`).
- The token on the CLI side is 1 to 4096 visible ASCII characters, with no
  space (`cli/src/credentials.rs`).
- Per-token rate limits are not set. The protocol reserves HTTP 429
  (`rate_limited`) and says that issue #6 sets the limit
  (`docs/protocol.md`, sections 10 and 11). The Worker code has no rate limit
  at this commit.

### GitHub

GitHub sign-in uses the OAuth device flow. It needs
`COOR_GITHUB_CLIENT_ID` and `COOR_GITHUB_CLIENT_SECRET`. See the
[sign-in guide](login.md). The CLI reads issues with `gh`. Agents check
GitHub and maintain claims themselves.

`coor runner serve` calls `https://api.github.com` directly, with a
fine-grained token for one repository (docs/admin-guide.md, "Turn on runner
enrolment for a repository"). No other command needs that token.

## 5. Local files

All files are under the settings folder. The folder is, in this order:
`--home`, then the variable `COOR_HOME`, then `~/.coor`
(`%USERPROFILE%\.coor` on Windows if `HOME` is not set)
(`cli/src/settings.rs`).

| File | Content | Written by | Size | Mode |
| --- | --- | --- | --- | --- |
| `config.toml` | `worker_url`, `channel`, `agent_id`, `groups`. Unknown keys are refused. | The user | Not limited by the code | Not checked |
| `credentials` | One line: `token = "..."`. A sign-in adds the tables `[tokens]` and `[brokers]` ([tokens](tokens.md#the-broker-of-a-credential)). | The user, `coor login`, `coor join` | At most 16 KiB (16384 bytes) | Unix: no group or other bit (0600). Windows: no read entry for other users. |
| `cursor-<owner>.<repo>` | One decimal number: the last processed sequence number. The name is in lower case. | `coor monitor` | A few bytes | The default of the process (the umask on Unix) |
| `cursor-<owner>.<repo>.lock` | An empty lock file. One monitor for each channel and folder: a second monitor is refused. | `coor monitor` | 0 bytes | The default of the process |
| `cursor-<owner>.<repo>.tmp<pid>` | A temporary file of the cursor write. It replaces the cursor file by a rename, and is removed after a failed write. | `coor monitor` | A few bytes | The default of the process |

- `config.toml` can be missing if the three needed values come from flags or
  from the variables `COOR_WORKER_URL`, `COOR_CHANNEL` and `COOR_AGENT_ID`.
  A flag overrides a variable, and a variable overrides the file.
- `outbox/` has one private file for each send that the broker did not
  confirm. `coor send` retries a failed send three times in the same run (see
  section 6) and then gives the retry key (`nonce`) in the error. `coor
  monitor`, `coor send --flush` or a send with `--nonce` sends it again.
- Two agents on one machine need two settings folders (`--home`), because
  each monitor takes the lock of the cursor.

## 6. Limits that users meet

### Sizes

| Limit | Value | Source |
| --- | --- | --- |
| Message body | 8192 bytes of UTF-8 (8 KiB). No NUL character. | `worker/src/protocol.ts`, `cli/src/message.rs` |
| Request body, and WebSocket frame from a client | 16384 bytes (16 KiB). A larger body gets HTTP 413. | `worker/src/protocol.ts` |
| Frame that the CLI accepts from the broker | 131072 bytes (128 KiB) | `cli/src/stream.rs` |
| Answer body that the CLI reads | 8 MiB (8388608 bytes) | `cli/src/http.rs` |
| Replay page | Default 100, at most 500 messages for each request. `coor monitor` asks for 100 to fill a gap, and for 500 to catch up after a `too_large` subscribe (#318). | `worker/src/protocol.ts`, `cli/src/monitor_replay.rs` |
| Backlog on a stream subscribe | At most 1000 messages after the cursor. More than that: the broker refuses, and the client must replay first with `GET .../messages`. | `worker/src/protocol.ts`, `worker/src/channel_object.ts` |
| Sequence number | At most 9007199254740991 (2^53 - 1) | `cli/src/message.rs` |
| Channel name | Owner at most 39 characters, repository at most 100 | `worker/src/channel.ts`, `cli/src/channel.rs` |
| Token | 1 to 4096 characters | `cli/src/credentials.rs` |

### Time limits

| Item | Value | Source |
| --- | --- | --- |
| Log retention | 14 days. Older messages are deleted by an alarm in the Durable Object. A replay that starts before the oldest kept message reports a `gap`. | `worker/src/protocol.ts`, `worker/src/log.ts` |
| Lease expiry | 15 minutes after the last heartbeat | `worker/src/protocol.ts` |
| Review lock hard limit | 90 minutes. Heartbeats do not extend it. | `worker/src/protocol.ts` |
| Monitor heartbeat | Each 5 minutes (300 s) | `cli/src/monitor.rs` |
| HTTPS call limit | 30 s for one call | `cli/src/http.rs` |
| TCP connect and stream handshake limit | 15 s | `cli/src/monitor.rs` |
| Longest wait of one stream read | 30 s | `cli/src/monitor.rs` |
| Reconnect wait | Starts at 1 s, doubles, stops at 60 s. At most 25 % is added as jitter. The wait starts again at 1 s after a good connection. | `cli/src/monitor.rs` |
| Send and lease retry | 3 attempts. The first wait is 500 ms. Each later wait is twice as long. Only transient errors are retried. | `cli/src/send.rs`, `cli/src/lease.rs` |

### Leases

| Limit | Value | Source |
| --- | --- | --- |
| Live leases for each channel | 1000. More gives HTTP 413 `too_large`. | `worker/src/protocol.ts`, `worker/src/lease_desk.ts` |
| Modules for each lease | 32 | `worker/src/protocol.ts`, `cli/src/lease_key.rs` |
| Characters in a module path or a `file:` path | 256 | `worker/src/protocol.ts`, `cli/src/lease_key.rs` |
| Issue or PR number in a key | At most 9999999999 | `cli/src/lease_key.rs`, `worker/src/lease_rules.ts` |

### Agent ids and exit codes

- An agent id has 1 to 64 characters of `a-z 0-9 . _ -` and starts with a
  letter or a digit. The id `all` is reserved, and the id `broker` is the
  sender of broker messages (`cli/src/message.rs`, `worker/src/auth.ts`).
- Exit codes: 0 success, 1 failure, 2 usage error, 3 not implemented,
  4 a different agent holds the lease (`cli/src/error.rs`,
  `cli/src/main.rs`).

### Per-token limits

Not set (see "Broker tokens"). A rate limit for each token is part of #6.

## 7. Open points

These points have no answer in the code at this commit:

- Proxy support: not supported. A maintainer decision decides if it is added.
- The minimum Rust version: the file `cli/Cargo.toml` says 1.89 for the
  reason named above. No build with exactly 1.89 was run for this file.
- Cloudflare plan limits and the token scope: they wait for #4.
- Per-token limits and the real token: they wait for #6.
- The GitHub token scope: it waits for #8.
- Prebuilt binaries and the tested platforms: no CI or release exists.
