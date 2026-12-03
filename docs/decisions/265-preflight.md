# 265: `coor preflight` before an agent session

- **Status**: proposed

## Chosen

- `coor preflight` prints one line and exits with its code: `READY full`
  (0), `READY review-only` (10), `WAIT <reason> [retry=<seconds>]` (20).
  Any other code is a preflight error; the loop treats it as WAIT. The
  error codes of the CLI (1, 2, 6) do not collide with 10 and 20.
- The checks run in order. The first WAIT wins, else `READY review-only`
  wins over `READY full`. The hook runs only when the built-in checks pass,
  so a host that must wait spends no time on project checks.
- The limits are in a `[preflight]` table of `config.toml`, each with a
  default (disk 5 GB, load 2 for each CPU, memory 512 MB, swap 90 %,
  hook timeout 120 s). The hook is the top-level key `preflight_hook`, as
  the issue names it. `settings.rs` refuses unknown keys, so it lists the
  two keys; only the preflight module reads them.
- The host data comes from tools that each system has: `df -P -k`,
  `/proc/loadavg` and `/proc/meminfo` on Linux, `sysctl` and `vm_stat` on
  macOS. No new dependency. A value that a host does not give (Windows)
  is not checked: an unknown value is not a WAIT. The parsers are pure
  functions with tests; there is no platform `cfg` in the module.
- A binary check runs `<name> --version`. `gh_login = true` adds
  `gh auth status`. Each call has a 15 s limit.
- The hook runs with no input and no argument. Its last output line that is
  not empty is the result. `READY` alone means `READY full`. A hook past
  its limit is killed: `WAIT preflight hook timeout`. Only the first 64 KiB
  of the output is kept.
- The broker does the token, pause and hold checks in one request:
  `POST .../preflight`. The CLI sends its local result; the broker stores
  the final result and answers with it. One round trip, and the console
  shows the same line as the agent.
  - HOLD/FREEZE: an operator `pause <agent>` command (the protocol
    template, section 4) gives `WAIT paused by operator retry=600` until a
    newer `resume`. `pause all` and the display name count too.
  - A merge hold (manual or red main) lowers `READY full` to
    `READY review-only`, not WAIT: a hold stops `next` and merges, but
    reviews still help, and the agent that fixes main must not be stopped.
  - `401`/`403` gives `WAIT coor token refused`. No answer gives
    `WAIT broker unreachable retry=60`. `404` (an older broker) keeps the
    local result with a warning on stderr.
- The report is a status, not a message: no log entry, no activity event,
  but Last seen moves. The broker keeps one row for each agent
  (`preflight_status`) and removes it after the 14-day retention.
- The web console shows the result under Last seen with its age, for
  example `WAIT: no build slot (2 min ago)`. It is a span in the existing
  cell, so it does not depend on the "Doing" column of #263; that column
  can take it over.
- The reason is one line of at most 200 characters, with no text of the
  token form. The CLI cleans it before the report; the broker refuses a bad
  one.

## Dropped

- Example hook scripts: the maintainer asked for none.
- The preflight line in the terminal console (`coor console`): a later
  change. The snapshot field is there.
- A `sysinfo` crate for the host data: a new dependency for four numbers.
- A WAIT for a merge hold: it would stop every agent while main is red.
- A separate `GET` for the pause and hold state: two requests and two
  results that can disagree.
