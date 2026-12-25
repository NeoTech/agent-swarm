# Names are checked in the form in which the broker stores them

Issue: #639. Status: taken alone, the maintainer reviews later.

## Chosen

- **The check is on the stored text.** A take checks the bodies of the
  `expire` and `release` messages of its key. A `job_start` checks the body of
  its notice. The channel object does this, because only it knows the holder.
- **Only a new record has the check.** The renewal, the release, the progress
  and the end of a record of an older broker have no new refusal.
- **The end of a record never fails because of a text.** `appendFirst` in
  `worker/src/stored_text.ts` stores the full message, or else a form with
  fewer names. If no form can be stored, the record ends with one diagnostic
  line. An error of the storage still rolls the step back.
- **The queue has the same rule.** An enqueue is checked in the text of its
  event. Each later event of the entry can go out with fewer names, so a
  `next`, a release, a cancel and an expiry work for each stored entry.
- **HTTP 400 for each request whose message the log does not store.** It was
  500. The storage transaction of the request changed nothing.
- **A new agent name and a login alias** of the token form are refused: no
  message can have such a sender.

## Why

The log checks the whole message. A check of one field does not give the same
result as a check of the text around it. The message of an ended record is a
report. The lease list, the presence answer and the queue list hold the state,
so a shorter report loses no state.

No migration is necessary: the first step after the update ends the record.
The message format does not change, so older and newer clients read it.

## Dropped

- A check at the edge only. The Worker does not know the holder of a token.
- A step at the start of the channel object that deletes such records. The
  usual end of a record does the same, and the readers get its message.
- A rule for the characters of a file key. It would refuse real paths.
- A refusal of a release because of its reason. The release goes on, and the
  message has no reason then.

## Validation

`worker/test/stored_form.test.mjs` has a test for each point, also with the
rows of an older broker in workerd and with a restored backup.
