# 387: Stalled session from a watch file

Issue: #387. Agent: coor387-alice. The wire format is in
[docs/protocol.md, section 26](../protocol.md#26-agent-status).

## 387.1 The stall limit is sent with the status

Chosen: `coor status set session --watch <file>` reads `[watch] stall_minutes`
from the `config.toml` of the host (default 20, 0 = off) and sends it as
`stall_min`. The broker stores it with the status.

Why: the issue says "set in the config". The channel object has no
environment and no broker-side config table. A limit that travels with the
status needs no new storage and no new route. Each host can choose its own
limit.

Dropped: a Worker environment variable (the Durable Object does not get the
environment) and a channel-wide rule (a new admin route for one number).

## 387.2 The monitor sends an age, not a time

Chosen: the progress report is `{"op": "progress", "age_s": N}`. The broker
computes the progress time with its own clock. It never moves it back.

Why: the Prime Directive says that expiry times come from the broker clock
only. A host with a wrong clock cannot make a session look fresh or stalled.

Dropped: `progress_at` as a host time in the body.

## 387.3 The path stays on the host

Chosen: the path is kept in `<home>/watch-<channel>-<agent>.txt`. The body to
the broker has only `watch: true`. The monitor notes never print the path.

Why: a path can hold a user name or a project name (Privacy rule).

## 387.4 What counts as progress

Chosen: a different size between two heartbeats (growth, or a rotation). The
first reading takes the mtime of the file. After a monitor restart this
means that one `touch` with no growth reads as progress one time; the effect
is small and the next reading is by size only. A file that is missing sends no
report, so the broker keeps the old progress and the session goes stalled
after the limit. The baseline on the broker is the later of the last progress
and the time of the `set`.

The limit is 0 (off) or 5 to 1440 minutes: the monitor reports at each
heartbeat (5 minutes), so a lower limit would show a false stall between two
reports.

Dropped: mtime alone (a `touch` would hide a hang).

## 387.5 Not in this change

The console bell rule for `stalled` (the issue says "can ring"). It needs a
rule in both consoles and the shared bell cases.
