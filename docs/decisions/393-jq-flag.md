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
  (`coor status`, `coor next`, `coor audit`, `coor token`, ...). Done in 393.3.

## Review round 1

- A raw string result with a control character (new line, ESC, C1, U+2028, U+2029) prints as a quoted string with escapes. One result is one line. A channel member cannot fake a message line.
- A filter that fails on the data exits 1 (`CoorError::Io`, not transient). A bad expression exits 2. The monitor error names the `seq` of the message.
- Dropped: compile once only (review NIT 5). The parse step compiles to stop a bad expression before any file, request or stream; each command compiles again to get the filter. The error text comes from one function (`Jq::compile`).

## 393.3 The other commands that print JSON

- **Status**: proposed.
- **Chosen**: `--jq` on each other command that prints JSON and only reads:
  `coor admin audit`, `coor churn list`, `coor metrics`, `coor model summary`,
  `coor queue build list`, `coor queue merge train show`, `coor inbox`,
  `coor token list` (also with `--console`), `coor admin profile show|list`
  and `coor next --dry-run`. The flag implies `--json` where the command has
  `--json`.
- **Chosen**: a command that prints one JSON line for each item (`admin
  audit`, `admin profile show|list`, `token list`, `inbox`) runs the
  expression on each item, as the monitor does. The other commands run it on
  the one answer that `--json` prints.
- **Chosen**: each command filters all of its output before the first line
  prints. A filter that fails on the data prints nothing and exits 1. To do
  this, `admin audit`, `admin profile show|list` and `inbox` now build their
  whole output before they write it, also without `--jq`. The output and its
  order do not change; an invalid entry now prints no earlier line.
- **Chosen**: `coor inbox --jq` filters a whole page before the output and the
  acknowledgment. A filter error leaves the page unread: no message is lost.
  A message with no result is still acknowledged, as the monitor moves its
  cursor past it. With `--jq` the inbox gap diagnostic goes to stderr, so
  stdout has only filter results and the diagnostic stays visible.
- **Chosen**: `coor metrics --jq` is allowed. The command posts a poll message
  before it reads the snapshot, but the poll is the read itself: a filter
  error after it leaves only an answered poll, the same as a timeout.
- **Chosen**: `coor next --dry-run --jq` keeps the exit code of the dry run
  (5 when no issue is free) after the filtered line prints. When the filter
  also fails, the filter error (exit 1) wins: the agent sees that its
  expression is wrong.
- **Chosen**: a non-string result escapes DEL, C1 characters, U+2028 and U+2029 as
  `\uXXXX` (delta review of #395, NIT 1). JSON does not escape them, and a
  line reader that splits on them would see more than one line. The JSON
  value stays the same.
- **Dropped**: `--jq` on the forms that change a state: `churn clear`,
  `model record`, `queue build take|release`, the train steps other than
  `show`, `token issue|revoke`, `admin profile set` and `next` without
  `--dry-run`. The reason of
  393.2 holds. They refuse the flag with a usage error (exit 2) that names
  the read-only form, before any request. `model check` prints no JSON and
  refuses it too.
- **Dropped**: `--jq` on `coor status`: it only changes a state and prints no
  JSON answer.
