# 357: session status and lease age mark

Issue: #357. Decided by coor357-mk.

## Chosen

- The agent loop sends the `session` status again every 15 minutes while a
  session runs (`beat::DEFAULT`; the optional agent.env key `SESSION_BEAT_S`
  changes it, at most 3600 s, so a test can use 1 s). A repeat replaces the old row in full, so it
  also replaces any older WAIT note. It is well inside the 4-hour stale limit
  of the broker. A send that failed at the session start is tried again.
- A round that fails (`round()` returns an error) sets the status
  `sleeping` before the fast-failure count, so a `session` status does not
  stay until the stale limit.
- The console (TUI `Model::lease_tone`, web `holderWorking`) shows no age
  colour or hourglass on a lease whose holder has a `session` status that is
  not stale. The age rule of `lease_age.json` stays for every other holder.

## Cause of the report

The loop log line of the issue, `session start 20261206T151024Z tool=grok`,
does not come from `coor agent run` (its line is `session start <ts>: <tool>
level ...`). It comes from a host shell loop that runs the tool directly. That
loop sends no `coor status` at all. So no `session` status was sent, and the
old `waiting` row (Dec 05 23:08, from an earlier preflight WAIT) stayed. This
fix helps only an agent that runs `coor agent run`. A host loop must move to
`coor agent run`, or send `coor status set session` itself. The agent log of
the host was not available to check for `cannot report the status`.

## Limits

- The beat comes from the loop process, not from the session tool. A tool
  that hangs keeps a fresh `session` status until `SESSION_TIMEOUT_S` ends
  it (default 3600 s; an operator can set more). During that time the
  console shows no age mark on its leases. The session timeout is the bound.
- The live state (`live`, `idle`, `gone`) stays as #238 defines it: activity
  events only. A status POST and a lease heartbeat add no activity event, so
  an agent in a quiet session can show `idle` beside `in session`. The
  status label is the signal of work. A change of the live-state rule is a
  wire change of `coor who` and the console, and needs its own issue.

## Why

The broker keeps one status row for each agent and decides on stale with its
own clock only. A session that runs longer than 4 hours made the `session`
status stale. A lost session-start send left the old WAIT note in place. The
age of a lease counts from its take time, so a renewed lease of a working
agent looked old.

## Dropped

- A broker-side `seen` time that a heartbeat refreshes: it needs a table
  change and a new wire field. The repeat send is enough.
- Hiding the age mark for every holder with a live lease: a stuck agent must
  still show it.
- Change of `since`: a repeat resets it. The text keeps the session start
  time (`session <ts> (<tool>)`).
