# Person messages and explicit acknowledgements

Status: proposed - waits for the maintainer.

## Choice

Use the channel message log for explicit acknowledgements. Add `kind: "ack"`
and require `reply_to` to name a kept text message. Use the existing nonce
rule to prevent duplicate acknowledgements on retry. Only a console session
can send an acknowledgement. Automatic inbox receipts do not send one.

The broker marks console text messages with `human: true`. An agent can also
set this flag on a text message. The flag is display data. It grants no access.
Keep the existing `web-console:<user>` identity. Accept that identity as a
message recipient so a person can reply to a console sender.

Keep unread sequence numbers in browser storage, per channel and viewer.
A click on a toast marks the message read in that browser. Only Seen sends
an acknowledgement. Browser notification permission requires a button click.
Notifications are off when the page starts.

Store the new fields in the existing log metadata column. Read the old
operator metadata format as well. Backup restore accepts both formats.
The CLI prints acknowledgements as `ack <seq> by <name>`. Other monitor
messages keep their JSON format.

## Reason

The existing log gives acknowledgements durable storage, replay, retention,
and retry identity. Browser storage gives each browser its own unread state.
The existing access checks refuse writes from a viewer login.

## Options dropped

Do not infer Seen from a page refresh or delivery receipt. Neither operation
proves that a person saw the message. Do not use a separate acknowledgement
store. It would need separate replay and backup rules. Do not enable browser
notifications without a user action.

## Validation

Use local broker tests, an isolated browser model, and CLI mock servers.
Do not use a real account, token, or settings folder.
