# 642: the full effect of a revoke, the kill switch and a restore

Issue: #642. Status: proposed. Decided by the worker alone (Autonomous Work
Law).

## 642.1 A revoke ends an open stream

- **Chosen**: each frame in and out of a stream asks the token table if the
  token of the stream is revoked. The close also marks the state of the socket
  as ended, for a stream that has no token. The code is in
  `worker/src/stream_desk.ts`.
- **Why**: a socket stays open until its client answers the close (RFC 6455,
  section 7). The table is the record of a revoke, so the rule holds for each
  path that revokes a token: a sign-in that replaces a console session too. A
  stream from before the update needs no mark.
- **Dropped**: only the mark. It holds only for a path that closes streams.

## 642.2 The kill switch and the sign-in

- **Chosen**: the kill switch turns the sign-in off and sets each live approval
  of an outside account to `revoked`, in its one transaction. The answer has
  `login` and `access_ended`. The `kill_switch` line has the result, and each
  ended approval has an `access_revoke` line.
- **Why**: the token guide says that only the admin secret can issue tokens
  after the kill switch. That needs the sign-in to be off. An approval must
  not come back when an admin turns the sign-in on later.
- **Stays**: a pending request gives no access. The console allow-list needs
  write access at GitHub and the sign-in, so it gives nothing while the
  sign-in is off. The guide tells the admin to look at the list first.
- **The first start after the update**: when the kept history has a kill
  switch, the broker completes the newest one, one time. The sign-in goes off.
  An approval that is older than the kill switch ends with its tokens. The
  login policy has no time, so the broker cannot see if an admin turned the
  sign-in on after the kill switch. It chooses off: the refusal is clear, and
  one command turns the sign-in on. Tokens of accounts with push access stay.
- **Dropped**: a change of the guide only; a history entry for the login
  policy (a different change).

## 642.3 The limits of a restore

- **Chosen**: the last sequence, the queue serial and the train serials are at
  most 10^12 below the largest exact integer. The last message time is at most
  5 minutes after the export time, the clock difference of
  [#224](224-restore-clock-skew.md). The hard limit and the gate deadlines of a
  train have the largest values of the train rules.
- **Why**: a counter goes up by 1 for each message or entry, so 10^12 steps
  are enough for each channel. A new message never gets a time before the last
  one, so the last time must be near the clock.
- **A channel past the limits** repairs itself. The sequence cannot go up, so
  the kept messages get new numbers. They start above 10^12: a reader with a
  cursor from before the restore then sees a gap and gets each message. A
  reader with a higher cursor gets a clear `400` and no silent loss. A message
  time more than 10 minutes ahead becomes the time of the repair, so the
  retention works again.
- **Dropped**: new numbers from 1 (a reader with a cursor from before the
  restore would skip messages); a check of the time texts in old lease events
  (the broker only shows them).
