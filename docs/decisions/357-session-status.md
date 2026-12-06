# 357: session status and lease age mark

Issue: #357. Decided by coor357-mk.

## Chosen

- The agent loop sends the `session` status again every 15 minutes while a
  session runs (`SESSION_BEAT`). A repeat replaces the old row in full, so it
  also replaces any older WAIT note. It is well inside the 4-hour stale limit
  of the broker. A send that failed at the session start is tried again.
- The console (TUI `Model::lease_tone`, web `holderWorking`) shows no age
  colour or hourglass on a lease whose holder has a `session` status that is
  not stale. The age rule of `lease_age.json` stays for every other holder.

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
