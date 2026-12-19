# 420: Stalled job from a log file and a time limit

Issue: #420. The model is [387: Stalled session from a watch file](387-stalled-session.md).
The wire format is in [docs/protocol.md, section 26](../protocol.md#26-agent-status).

## 420.1 Jobs travel on the status route

Chosen: three new `op` values on `POST .../status` (`job_start`, `job_progress`,
`job_end`), stored in a new `jobs` table of the channel object. The owner is the
agent of the token.

Why: the route, its token rules, its size limit and its edge check exist
already. A new route would need a new action in the gate table and a new
Worker route for the same rules.

Dropped: a new `/jobs` route; a job as a second status row of the agent (a status
has one row for each agent).

## 420.2 Two triggers, one rule, the broker clock

Chosen: stalled when the broker time is past the later of the start and the last
progress by `stall_min` (trigger 1, `no_growth`), or past the start by `limit_min`
(trigger 2, `over_time`). The monitor sends an age of the last growth, never a time
and never the path, as in 387.2 and 387.3. The limit of trigger 2 needs no report.

Why: expiry times come from the broker clock only (Prime Directive). A job with a
time limit and no log needs no monitor.

Dropped: a limit on the host (a host with a wrong clock could hide a hang).

## 420.3 One notice

Chosen: the broker writes one `event` message `job_stalled` from `broker` to the
owner, in the same transaction that sets `notified_ms` of the job. The alarm is set
for the next trigger, and each status request also looks. A new start of the same
name is a new run and can send a new notice.

Why: the issue says "one notice to the job's owner". An event to the owner reaches
the monitor of the owner, which prints it; the log keeps it for the replay. A
`msg` would be read as an order or a person message.

Dropped: a notice to `all` (it is the owner's job); a repeat for a job that
recovers and stalls again in one run (one notice for one run).

## 420.4 Where it shows

Chosen: `jobs` in the presence answer (`coor who` prints a second table, and
`coor job list` the same table) and `jobs` on each agent row of the console snapshot
(the web console adds one red line to the Status cell for each stalled job).

Not in this change: the terminal console (the field is in the snapshot) and a
console bell for a stalled job. The session bell (387) is a different counter.
