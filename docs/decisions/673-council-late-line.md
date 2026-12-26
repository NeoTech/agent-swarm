# 673: a council command says when its line does not count

Issue: NeoTech/agent-swarm#673. It adds to `413-council.md` and
`666-council-voters.md`. No line form and no count changes.

## Chosen

- **The log decides, after the send.** `reply` and `settle` already read the
  council again after they send. Now they compare that state with their line.
  The clock of the caller only stops a line that is late for sure.
- **`reply` prints a `note:` line and gives exit 0**, as for a round that
  moved on. The line is in the log, so it is not a refused command. The note
  comes for a first answer, a change, an equal answer and a `withdraw`. An
  answer counts when the state has an answer of the caller with a higher
  sequence number than before. Thus an equal late answer also gets the note.
- **`settle` gives exit 4 when the council is closed or stopped.** The rule is
  the same with and without voters, and for each line of `settle`: `SETTLED`,
  `ROUND` and `UNSETTLED`. The issue names `SETTLED` only, but the other two
  had the same wrong answer.
- **A `CLOSE` directly after `SETTLED` also gives exit 4.** The line counted,
  but `status` says `settled: no`. A seeker that reads exit 0 would act on a
  decision that is stopped.
- **The error says if the `ASK:` line went out.** `UNSETTLED` and `ASK:` are
  sent before the check, as before. A failed read between them must not keep
  the question from the maintainer.
- **`seek` names the id when a later line fails.** The error keeps the exit
  code of its cause, but it is not transient: a repeat of the whole command
  makes a second council. A council without voters gets the same text.

## Limits

- `settle` reads the log one more time after `ROUND`, `UNSETTLED` and a
  `SETTLED` without voters. If that read fails, the line is sent and `settle`
  gives the error of the read. `status` then shows the state.
- A `CLOSE` that arrives after the read is not seen. `status` shows it.

## Dropped

- An exit code that is not 0 for a late `reply`: the reply that comes after a
  new round has exit 0 and a note since #413, and one command must not have two
  answers for the same case.
- A `CLOSE` that `seek` sends itself after a failed line: the broker did not
  answer, so this line would fail too, and a list that did arrive is good.
