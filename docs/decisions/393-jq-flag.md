# 393: the `--jq` flag

Issue: #393. The flag has the meaning of `gh --jq`.

## 393.1 The jq engine

- **Status**: proposed.
- **Chosen**: the jaq libraries, `jaq-core` 3.1.2, `jaq-std` 3.0.4 and
  `jaq-json` 2.0.3. They run the jq language inside `coor`. No `jq` program is
  necessary on the host. The jaq security notes say that a filter cannot start
  I/O.
- **Licences**: `jaq-core`, `jaq-std` and `jaq-json` are MIT. The new
  transitive crates are MIT, Apache-2.0, Unlicense, Zlib or BSL-1.0 (`ryu`),
  and `self_cell` is `Apache-2.0 OR GPL-2.0-only`: `coor` takes it under
  Apache-2.0. `cargo deny check licenses` passes.
- **Why**: the issue asks for the `gh` meaning and for no host `jq`. A hand
  written subset would differ from `jq` on the first real expression.
  The crates build on Windows, Linux and macOS from source.
- **Dropped**: a hand written path filter (wrong on `select`, `map`, `//`);
  a call to a `jq` or `gojq` program (the host may have none).

## 393.2 The commands and the output

- **Chosen**: `--jq` is on the commands that print JSON and only read:
  `coor who`, `coor lease list`, `coor queue <kind> list` and `coor monitor`.
  A string result prints without quotes. Any other result prints as one line
  of compact JSON. Each result has its own line. This is the `gh` rule.
- **Chosen**: `coor who --jq` implies `--json`. The expression runs on the
  object that `--json` prints (after `--live`).
- **Chosen**: `coor monitor --jq` runs the expression on the JSON of each
  message that the reader wants, and prints each result at once. A message
  with no result prints nothing, but the cursor moves past it, and `--once`
  waits for the first printed result.
- **Chosen**: the expression is compiled while the command line is parsed. A
  bad expression is a usage error (exit code 2). The command has not read the
  credentials, opened a stream or sent a request.
- **Chosen**: an expression that fails on one monitor message (for example
  `.body | keys`) ends the monitor with exit code 2. The cursor stays before
  that message, so no message is lost. The help text names the `?` operator.
- **Dropped**: `--jq` on the operations that change a state (`lease take`,
  `lease renew`, `lease release`, `queue ... enqueue` and the other queue
  operations). A runtime error of the filter would come after the change, and
  the command would then fail with a state that is already changed. These
  commands refuse the flag with a usage error.
- **Not done in this slice**: `--jq` on the other commands that print JSON
  (`coor status`, `coor next`, `coor audit`, `coor token`, ...).

## Review round 1

- A raw string result with a control character (new line, ESC, C1, U+2028, U+2029) prints as a quoted string with escapes. One result is one line. A channel member cannot fake a message line.
- A filter that fails on the data exits 1 (`CoorError::Io`, not transient). A bad expression exits 2. The monitor error names the `seq` of the message.
- Dropped: compile once only (review NIT 5). The parse step compiles to stop a bad expression before any file, request or stream; each command compiles again to get the filter. The error text comes from one function (`Jq::compile`).
