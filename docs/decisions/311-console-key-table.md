# 311: one key table for the console

Status: decided without the maintainer (NeoTech/agent-swarm#311).

## Chosen

- `cli/src/console/keys.rs` is the table. The handler asks it for the action of
  a key. The footer and the help are made from it. A key that is not in the
  table does nothing, except text in a field and the "any other key" of a
  broadcast question.
- The search, send, question, quit and help states are separate modal contexts.
  One key can then have one action in each state.
- `Enter` (JSON) and `f` (message kind) act in the Messages view only. Before,
  they also changed hidden state in the other views.
- The help is modal. Only scroll, close and quit keys act while it is open.
  Before, each key also acted on the panes under the help.
- The help covers the panes only, at most 90 columns. When a side strip would
  be under 10 columns, the help takes the full width. The header, the send box
  and the status box stay.
- The footer stays in the bottom border of the status box. It stops at the
  first key that does not fit. `?` is last. In a field or a question, `?` is
  text or an answer, so the footer there does not show it.
- A viewer footer does not show the send keys. The help shows all keys.
- While a send waits for retry, `b`, `F2`, Up/Down in the To field and
  Backspace are off. One rule (`keys::held`) takes them from the handler and
  the footer.

## Dropped

- A status note on `b` and `F2` during a retry: the footer would still offer
  keys that do not do their work.
- A help that also covers the send box: the issue asks for an overlay over the
  panes.
- New texts for the panel titles that name a key. The later parts of #302
  replace the send box and the titles.
