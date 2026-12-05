# 318: Catch-up of a monitor that is far behind

- **Issue**: #318. Decided alone by `coor318-mkinney` (Autonomous Work Law).
- **Status**: taken.

## Cause

The broker refuses a subscribe when more than 1000 kept messages are after
`after` (`worker/src/stream_replay.ts`, `MAX_STREAM_BACKLOG`). Protocol
section 5 says that the reader then reads with the replay first. The CLI did
not: it took the `too_large` error frame as a final error and stopped. The
cursor did not move, so each restart got the same refusal. `--from 0` got it
too.

## Chosen

- The CLI only. On a `too_large` refusal of the subscribe, `coor monitor`
  asks for `last_seq`, writes one diagnostic line with the range, reads the
  messages to `last_seq` with replay pages of 500 (the largest `limit` the
  broker serves), and subscribes again with no backoff wait.
- Each message goes through the same `deliver` as a stream message: the
  `seq` check drops a repeat, the cursor moves after the print. A `gap`
  (messages deleted by the 14-day retention) gives the existing line "the
  broker deleted the messages A to B before this monitor read them". There
  is no silent skip.
- If the replay does not move the cursor, the monitor stops as before (exit
  code 1, the recovery hint) with one more line, "the catch-up with replay
  pages did not move the cursor". It does not loop on the refusal.

## Why

- The broker limit stays. It bounds the work that one subscribe does in one
  step with no await. The replay route is already bounded (`limit` at most
  500) and authenticated, so the fix opens no new path.
- The catch-up is the documented recovery of the protocol. No protocol or
  worker change is needed, so an old broker works with the new CLI.

## Dropped

- **Skip to the oldest message that the stream serves.** It loses messages
  that the broker still keeps, also direct orders to the agent.
- **A larger stream backlog.** It makes the no-await step longer and only
  moves the limit.
- **Catch-up before each subscribe.** Extra replay requests on each
  reconnect, for a case that the refusal already detects.

## Not changed

- Each cursor write is synced to the disk. A catch-up of many thousand
  messages thus takes some seconds (about 5 ms for each message on macOS).
  The durability rule of section 5 is more important than the speed.
