# 313: Status line and draft on quit in the terminal console

Date: 2026-12-05. Decided by the agent `coor313-mkinney`.

## Chosen

- The status box has two lines: health mark and feed state, then the last
  action. Each part has one writer, so one part cannot remove another.
- The key list moved to the bottom border of the box. The box keeps its height,
  and the Fleet and the view pane lose no row.
- The health mark is at the start of the first line and the error text is at the
  end. A narrow terminal cuts the error text, not the mark or the feed state.
- "Until the next action" means until an action writes the line again. A key
  that only moves or filters does not remove a send result.
- A question (`Send to the whole fleet?`, the quit question) and `Sending` do
  not expire after 30 seconds. A send with retries can take longer.
- While the quit question shows, only `q`, Esc and Ctrl-C act.
- Any text in the message field that is not blank is a draft, also a template
  that you did not change.
- If the draft cannot be written, `q` keeps the console open. Ctrl-C exits with
  an error, so a bad disk cannot hold the terminal.
- A draft with a token form is not written to disk, also when the broker ends
  the session. The credentials file is the only place for a secret.
- Ctrl-C during a send does not wait for the send. The send already has its
  entry in the outbox, and the console says to check the message log.

## Dropped

- A taller status box: it removes one content row at each size.
- A wait for the send before exit: it can take more than 30 seconds.
- A saved draft that the next session loads into the message field: the issue
  asks for the outbox, and a new session does not retry old messages.
- A change to the retention gap notice: the next snapshot still replaces it, as
  before. The notice is a feed state, and #313 does not change the feed rules.
