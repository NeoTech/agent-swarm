# 523: who can send and end a FREEZE

Issue: NeoTech/agent-swarm#523. Before this change each token that can send
could freeze each agent loop with a text, and only that sender could end it.

## Decided by the maintainer (2026-12-30)

- Only a coordinator or an admin can send a `FREEZE` and can end it.
- Each coordinator or admin can end each `FREEZE`, also one of a different
  sender.
- `HOLD` stays as it is. A `FREEZE` gets no time limit.

## Chosen

- **The broker refuses and marks.** A refusal (HTTP 403) tells the sender
  that the word had no effect, and it also protects an agent with an older
  CLI. The mark `may_freeze: true` lets a reader end the `FREEZE` of a
  different sender. The broker writes it from the token and the lease table.
  A client cannot set it, and a message text cannot give it.
- **One rule with the typed commands.** "Coordinator or admin" is the set
  that can send a typed command: `admin`, the role `coordinator`, the holder
  of `coordinator:main` (#192) and a full web console login (the
  maintainer). A GitHub console session is not in this set.
- **A new field, not `authority`.** `authority` has the values of the update
  order, and a restore refuses it on each other message (#274).
- **A text `FREEZE` with no mark is `HOLD all`.** The reader cannot know the
  role. To obey it as a `FREEZE` keeps the fault. To drop it loses the stop
  of a coordinator on an older broker. `HOLD all` is a stop that each sender
  has, and it ends after 4 hours.
- **A kept `FREEZE` of an older version stays** until an `UNFREEZE` with the
  mark, or one of its sender. The update drops no stop.

## Dropped

- **Only the broker refusal.** A reader then cannot tell the `UNFREEZE` of a
  coordinator from one that is in the log from before the update.
- **Only the mark.** The sender gets no answer, and an older CLI still obeys
  each `FREEZE`.
- **A role lookup of `from` in the client.** Two tokens with different roles
  can have the same agent id.

## Not changed

- `HOLD all` of each sender still pauses each loop for 4 hours, again and
  again, and only that sender ends it with `GO`. `STOP` is the same as
  `HOLD`. A change needs the maintainer.
- A worker token can take a free `coordinator:main` and then send a
  `FREEZE`, as it can send typed commands (#192). A `sender` token cannot.
